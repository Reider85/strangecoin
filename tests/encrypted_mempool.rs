//! S5-core-P04: threshold-encryption mempool — node integration + RPC.
//!
//! Covers the КГ evidence: mining-path isolation through an injected mock
//! decryptor (`open` never called by block assembly, reveals only at
//! `sealed_height + SEALED_REVEAL_DELAY`), replay/duplicate rejection by
//! ciphertext-txid, honest `SealedInvalid` receipt on a bad reveal, the
//! `sc_sendSealedTransaction` / `sc_getSealedTransaction` RPC surface and
//! the e2e seal → include → decrypt-after-N → execute flow.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::rpc_helpers::{assert_code, post, request, result};
use serde_json::json;
use strangecoin::blockchain::block_executor::{now_secs, validate_and_apply, BlockView};
use strangecoin::error::StrangecoinError;
use strangecoin::mempool::encrypted::{Decryptor, TrustedKeyHolder};
use strangecoin::serialize::{compute_tx_root, serialize_transaction_signed, txid};
use strangecoin::{Block, BlockchainFacade, Transaction};
use strangecoin_api::backend::{ChainBackend, MockChainBackend};
use strangecoin_api::JsonRpcServer;
use strangecoin_core::mempool::encrypted::{build_reveal, txid_of_sealed, EncryptedError};
use strangecoin_core::types::{RevealTx, SealedTx};
use strangecoin_core::vm::TxStatus;

const SCIP_ENCRYPTED_MEMPOOL: u32 = 5;
const HOLDER_SEED: [u8; 32] = [7u8; 32];
const SALT: [u8; 32] = [9u8; 32];

struct CountingDecryptor {
    inner: TrustedKeyHolder,
    opens: Arc<AtomicUsize>,
    reveal_builds: Arc<AtomicUsize>,
}

impl Decryptor for CountingDecryptor {
    fn seal(&self, inner: &Transaction, salt: [u8; 32]) -> Result<SealedTx, EncryptedError> {
        self.inner.seal(inner, salt)
    }

    fn open(&self, sealed: &SealedTx) -> Result<Transaction, EncryptedError> {
        self.opens.fetch_add(1, Ordering::SeqCst);
        self.inner.open(sealed)
    }

    fn build_reveal(
        &self,
        sealed: &SealedTx,
        sealed_height: u64,
    ) -> Result<RevealTx, EncryptedError> {
        self.reveal_builds.fetch_add(1, Ordering::SeqCst);
        self.inner.build_reveal(sealed, sealed_height)
    }
}

struct Fixture {
    facade: BlockchainFacade,
    sender: String,
    recipient: String,
    inner: Transaction,
    sealed: SealedTx,
    sealed_id: [u8; 32],
    opens: Arc<AtomicUsize>,
    reveal_builds: Arc<AtomicUsize>,
    _dir: common::TestDir,
}

fn encrypted_fixture(tag: &str) -> Fixture {
    let dir = common::TestDir::new(tag);
    let facade = common::create_test_blockchain(dir.path());
    facade.set_devnet_enabled(true).unwrap();
    let (sender, key) = common::generate_keypair();
    let recipient = common::generate_keypair().0;
    facade.with_state_cache_mut(|sc| sc.credit(&sender, 1_000_000_000));
    facade
        .force_scip_activation(SCIP_ENCRYPTED_MEMPOOL, 1)
        .unwrap();

    let opens = Arc::new(AtomicUsize::new(0));
    let reveal_builds = Arc::new(AtomicUsize::new(0));
    let decryptor = CountingDecryptor {
        inner: TrustedKeyHolder::from_seed(&HOLDER_SEED),
        opens: Arc::clone(&opens),
        reveal_builds: Arc::clone(&reveal_builds),
    };
    facade.set_encrypted_mode(true, Some(Arc::new(decryptor)));

    let mut inner = Transaction::transfer(&sender, &recipient, 5_000, 1, 3);
    if let Transaction::Transfer(ref mut t) = inner {
        t.max_fee_per_gas = 1_000;
        t.max_priority_fee_per_gas = 0;
    }
    common::sign_transaction(&mut inner, &key);
    let holder = TrustedKeyHolder::from_seed(&HOLDER_SEED);
    let sealed = holder.seal(&inner, SALT).unwrap();
    let sealed_id = txid(&Transaction::Sealed(sealed.clone()));
    assert_eq!(sealed_id, txid_of_sealed(&sealed.ciphertext, &SALT));

    Fixture {
        facade,
        sender,
        recipient,
        inner,
        sealed,
        sealed_id,
        opens,
        reveal_builds,
        _dir: dir,
    }
}

fn mine_encrypted(facade: &BlockchainFacade, blocks: u64) -> Vec<Block> {
    strangecoin::devnet_core::mine_instant(facade, blocks).unwrap()
}

#[test]
fn isolation_and_deferred_execution_at_height_plus_n() {
    let fx = encrypted_fixture("encrypted_e2e");
    let submitted = fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .unwrap();
    assert_eq!(submitted, fx.sealed_id);
    assert_eq!(fx.facade.encrypted_pool_len(), 1);

    // Height 1: carrier is included; mining path never opened the payload.
    let blocks = mine_encrypted(&fx.facade, 1);
    let carrier_block = &blocks[0];
    assert_eq!(carrier_block.index, 1);
    assert!(
        carrier_block
            .transactions
            .iter()
            .any(|tx| tx.is_sealed() && txid(tx) == fx.sealed_id),
        "carrier must be committed"
    );
    assert!(
        carrier_block.transactions.iter().all(|tx| !tx.is_reveal()),
        "reveal must not appear at inclusion height"
    );
    // Isolation: the plaintext inner transaction bytes are not in the block.
    let plain_bytes = serialize_transaction_signed(&fx.inner);
    let block_bytes = strangecoin_core::serialize::serialize_block(carrier_block);
    assert!(
        !block_bytes
            .windows(plain_bytes.len())
            .any(|window| window == plain_bytes.as_slice()),
        "sealed payload plaintext must not leak into the carrier block"
    );
    assert_eq!(fx.reveal_builds.load(Ordering::SeqCst), 0);
    assert_eq!(fx.opens.load(Ordering::SeqCst), 0);
    assert_eq!(fx.facade.get_balance(&fx.recipient), 0);
    assert_eq!(fx.facade.get_balance(&fx.sender), 1_000_000_000);

    // Height 2 (H+1): still no reveal.
    let blocks = mine_encrypted(&fx.facade, 1);
    assert_eq!(blocks[0].index, 2);
    assert!(blocks[0].transactions.iter().all(|tx| !tx.is_reveal()));
    assert_eq!(fx.reveal_builds.load(Ordering::SeqCst), 0);
    assert_eq!(fx.facade.get_balance(&fx.recipient), 0);

    // Height 3 (H+2): trusted holder releases the reveal; inner executes.
    let blocks = mine_encrypted(&fx.facade, 1);
    let reveal_block = &blocks[0];
    assert_eq!(reveal_block.index, 3);
    assert!(
        reveal_block
            .transactions
            .iter()
            .any(|tx| matches!(tx, Transaction::Reveal(r) if r.sealed_txid == fx.sealed_id)),
        "reveal must be included at H + SEALED_REVEAL_DELAY"
    );
    assert_eq!(fx.reveal_builds.load(Ordering::SeqCst), 1);
    assert_eq!(
        fx.opens.load(Ordering::SeqCst),
        0,
        "block assembly must never call open(); only the trusted holder releases a reveal"
    );
    assert_eq!(fx.facade.get_balance(&fx.recipient), 5_000);
    assert_eq!(fx.facade.get_nonce(&fx.sender), 1);
    let sender_after = fx.facade.get_balance(&fx.sender);
    assert!(
        sender_after < 1_000_000_000 - 5_000,
        "inner transfer + fee must leave the sender"
    );
    let receipt = fx
        .facade
        .tip_receipts()
        .into_iter()
        .find(|r| r.txid == fx.sealed_id)
        .expect("execution receipt keyed by ciphertext commitment");
    assert_eq!(receipt.status, TxStatus::Success);

    // Lifecycle reporting follows the chain.
    let status = fx.facade.sealed_status(&fx.sealed_id).unwrap();
    assert_eq!(status.state, "revealed");
    assert_eq!(status.sealed_height, Some(1));
    assert_eq!(status.reveal_height, Some(3));

    // Replay of the same ciphertext commitment (peer path + RPC path).
    assert!(!fx.facade.insert_sealed_from_peer(fx.sealed.clone()));
    assert!(fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .is_err());
}

#[test]
fn duplicate_and_replay_are_rejected_by_ciphertext_commitment() {
    let fx = encrypted_fixture("encrypted_dup");
    let first = fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .unwrap();
    assert_eq!(first, fx.sealed_id);
    let err = fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .unwrap_err();
    assert!(err.to_string().contains("duplicate sealed"), "{err}");
    // Peer path: duplicate returns false (no relay), fresh one returns true.
    assert!(!fx.facade.insert_sealed_from_peer(fx.sealed.clone()));
    let holder = TrustedKeyHolder::from_seed(&HOLDER_SEED);
    let mut other = Transaction::transfer(&fx.sender, &fx.recipient, 7, 2, 3);
    if let Transaction::Transfer(ref mut t) = other {
        t.max_fee_per_gas = 1_000;
    }
    // Sender/signature validity is a post-decryption rule, so admission only
    // checks the envelope: a fresh commitment is accepted once.
    let other_sealed = holder.seal(&other, [11u8; 32]).unwrap();
    assert!(fx.facade.insert_sealed_from_peer(other_sealed));
    // Tampering the ciphertext changes the commitment -> distinct admission,
    // but AEAD fails at reveal (covered separately); cap checks happen first.
    let mut oversize = fx.sealed.clone();
    oversize.ciphertext =
        vec![0u8; strangecoin_core::mempool::encrypted::MAX_SEALED_CIPHERTEXT + 1];
    assert!(fx.facade.submit_sealed_transaction(oversize).is_err());
}

#[test]
fn invalid_reveal_yields_sealed_invalid_receipt_and_executes_nothing() {
    let fx = encrypted_fixture("encrypted_invalid");
    let _ = fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .unwrap();
    let _ = mine_encrypted(&fx.facade, 1); // height 1: carrier
    let _ = mine_encrypted(&fx.facade, 1); // height 2: empty (no reveal due yet)
    assert_eq!(fx.facade.get_balance(&fx.recipient), 0);

    // Craft H+2 manually with a reveal whose key is wrong: commitment and
    // carrier linkage hold, AEAD open fails -> honest SealedInvalid receipt.
    let holder = TrustedKeyHolder::from_seed(&HOLDER_SEED);
    let mut bad = build_reveal(&fx.sealed, holder.key(), 1).unwrap();
    bad.key = [0x99; 32];
    common::craft_block_at(&fx.facade, vec![Transaction::Reveal(bad)], 3);

    let tip = fx.facade.tip().unwrap();
    assert_eq!(tip.index, 3);
    let receipt = fx
        .facade
        .tip_receipts()
        .into_iter()
        .find(|r| r.txid == fx.sealed_id)
        .expect("SealedInvalid receipt");
    assert_eq!(receipt.status, TxStatus::SealedInvalid);
    assert_ne!(receipt.status, TxStatus::Success);
    assert_eq!(fx.facade.get_balance(&fx.recipient), 0);
    assert_eq!(fx.facade.get_balance(&fx.sender), 1_000_000_000);
    assert_eq!(fx.facade.get_nonce(&fx.sender), 0);
    assert_eq!(
        fx.facade.get_balance("miner"),
        0,
        "miner earns no fee on an invalid reveal"
    );
    let status = fx.facade.sealed_status(&fx.sealed_id).unwrap();
    assert_eq!(status.state, "sealed_invalid");
}

/// Build and validate a child block directly (no panicking craft helper, so
/// the facade lock is never poisoned by a rejected block).
fn validate_child(fx: &Fixture, transactions: Vec<Transaction>) -> Result<(), String> {
    let chain = fx.facade.chain_snapshot();
    let parent = chain.last().unwrap().clone();
    let height = parent.index + 1;
    let mut children = vec![Transaction::coinbase("coinbase", "miner", 0, 3)];
    children.extend(transactions);
    let mut block = Block {
        scip_signals: 0,
        base_fee_per_gas: parent.base_fee_per_gas,
        index: height,
        timestamp: parent.timestamp + 1,
        transactions: children,
        previous_hash: parent.hash.clone(),
        hash: String::new(),
        nonce: 0,
        target: parent.target.clone(),
        consensus_version: 4,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    block.tx_root = compute_tx_root(&block.transactions);
    block.hash = hex::encode(strangecoin_core::serialize::block_hash(&block));
    let parent_state = fx.facade.state_snapshot().to_state();
    let codes = std::collections::HashMap::new();
    let view = BlockView::new(&chain, now_secs(), fx.facade.allow_grant_blocks(), 4, 3)
        .with_allow_zero_state_root(true)
        .with_codes(&codes);
    validate_and_apply(&parent_state, &block, &view)
        .map(|_| ())
        .map_err(|err| err.to_string())
}

#[test]
fn reveal_before_delay_is_rejected_by_consensus_and_no_double_reveal() {
    let fx = encrypted_fixture("encrypted_timing");
    let _ = fx
        .facade
        .submit_sealed_transaction(fx.sealed.clone())
        .unwrap();
    let _ = mine_encrypted(&fx.facade, 1); // height 1 carrier
    let reveal = build_reveal(
        &fx.sealed,
        TrustedKeyHolder::from_seed(&HOLDER_SEED).key(),
        1,
    )
    .unwrap();

    // Reveal at H+1 (height 2) is rejected by validate_and_apply.
    let early = validate_child(&fx, vec![Transaction::Reveal(reveal.clone())]);
    assert!(early.is_err(), "reveal at H+1 must be rejected");
    let early = early.unwrap_err();
    assert!(
        early.contains("SEALED_REVEAL_DELAY"),
        "expected delay boundary rejection, got: {early}"
    );
    assert_eq!(fx.facade.tip().unwrap().index, 1);

    // Advance to height 2, then include the valid reveal at H+2 (height 3).
    let _ = mine_encrypted(&fx.facade, 1);
    assert_eq!(fx.facade.tip().unwrap().index, 2);
    common::craft_block_at(&fx.facade, vec![Transaction::Reveal(reveal.clone())], 3);
    assert_eq!(fx.facade.tip().unwrap().index, 3);
    assert_eq!(fx.facade.get_balance(&fx.recipient), 5_000);

    // A second reveal of the same carrier at height 4 is rejected.
    let double = validate_child(&fx, vec![Transaction::Reveal(reveal)]);
    assert!(double.is_err(), "double reveal must be rejected");
    let double = double.unwrap_err();
    assert!(
        double.contains("already revealed"),
        "expected already-revealed rejection, got: {double}"
    );
}

#[test]
fn encrypted_mode_is_off_by_default_and_rejects_sealed_submit() {
    let dir = common::TestDir::new("encrypted_default_off");
    let facade = common::create_test_blockchain(dir.path());
    assert!(!facade.encrypted_mode_enabled());
    let holder = TrustedKeyHolder::from_seed(&HOLDER_SEED);
    let mut inner = Transaction::transfer("a", "b", 1, 1, 3);
    *inner.signature_mut() = vec![1; 65];
    let sealed = holder.seal(&inner, SALT).unwrap();
    let err = facade.submit_sealed_transaction(sealed).unwrap_err();
    assert!(err.to_string().contains("disabled"), "{err}");
    assert!(matches!(err, StrangecoinError::EncryptedMempoolDisabled));
}

#[tokio::test]
async fn rpc_sc_send_and_get_sealed_transaction() {
    let fx = encrypted_fixture("encrypted_rpc");
    let server = JsonRpcServer::new(
        Default::default(),
        Arc::new(fx.facade.clone()) as Arc<dyn ChainBackend>,
    );
    let wire = serialize_transaction_signed(&Transaction::Sealed(fx.sealed.clone()));

    // Unknown sealed txid -> typed -32043 (not found).
    let missing = post(
        &server,
        request(
            1,
            "sc_getSealedTransaction",
            json!([format!("0x{}", hex::encode(fx.sealed_id))]),
        ),
    )
    .await;
    assert_code(&missing, -32043);

    // Malformed envelope -> -32041; bad hex -> -32602.
    let bad_hex = post(
        &server,
        request(2, "sc_sendSealedTransaction", json!(["0xzz"])),
    )
    .await;
    assert_code(&bad_hex, -32602);
    let bad_env = post(
        &server,
        request(3, "sc_sendSealedTransaction", json!(["0x00"])),
    )
    .await;
    assert_code(&bad_env, -32041);

    // Valid envelope -> ciphertext txid (result is a 0x-hex string).
    let sent = post(
        &server,
        request(
            4,
            "sc_sendSealedTransaction",
            json!([format!("0x{}", hex::encode(&wire))]),
        ),
    )
    .await;
    assert_eq!(
        result(&sent).as_str(),
        Some(format!("0x{}", hex::encode(fx.sealed_id)).as_str())
    );
    // Duplicate -> typed transaction rejected (-32042).
    let dup = post(
        &server,
        request(
            5,
            "sc_sendSealedTransaction",
            json!([format!("0x{}", hex::encode(&wire))]),
        ),
    )
    .await;
    assert_code(&dup, -32042);

    // Status while pooled: deterministic object with `state = pending_pool`.
    let pooled = post(
        &server,
        request(
            6,
            "sc_getSealedTransaction",
            json!([format!("0x{}", hex::encode(fx.sealed_id))]),
        ),
    )
    .await;
    let pooled_result = result(&pooled);
    assert_eq!(pooled_result["state"], "pending_pool");
    assert_eq!(pooled_result["sealedHeight"], json!(null));
    assert_eq!(pooled_result["gasUsed"], json!(null));

    // Mine through the reveal boundary and re-query over RPC.
    let _ = mine_encrypted(&fx.facade, 3);
    let done = post(
        &server,
        request(
            7,
            "sc_getSealedTransaction",
            json!([format!("0x{}", hex::encode(fx.sealed_id))]),
        ),
    )
    .await;
    let done_result = result(&done);
    assert_eq!(done_result["state"], "revealed");
    assert_eq!(done_result["sealedHeight"], json!("0x1"));
    assert_eq!(done_result["revealHeight"], json!("0x3"));
    // Byte-identical repeated call (determinism #23).
    let again = post(
        &server,
        request(
            8,
            "sc_getSealedTransaction",
            json!([format!("0x{}", hex::encode(fx.sealed_id))]),
        ),
    )
    .await;
    assert_eq!(done_result, &again["result"]);
    assert_eq!(fx.facade.get_balance(&fx.recipient), 5_000);
}

#[test]
fn rpc_surface_is_honestly_unsupported_on_a_plain_backend() {
    let backend = MockChainBackend::default();
    let error =
        strangecoin_api::sc::dispatch("sc_sendSealedTransaction", Some(&json!(["0x00"])), &backend)
            .unwrap_err();
    // Malformed envelope is caught first (-32041).
    assert_eq!(error.code(), -32041);
    let valid = serialize_transaction_signed(&Transaction::Sealed({
        let holder = TrustedKeyHolder::from_seed(&HOLDER_SEED);
        let mut inner = Transaction::transfer("a", "b", 1, 1, 3);
        *inner.signature_mut() = vec![2; 65];
        holder.seal(&inner, SALT).unwrap()
    }));
    let error = strangecoin_api::sc::dispatch(
        "sc_sendSealedTransaction",
        Some(&json!([format!("0x{}", hex::encode(valid))])),
        &backend,
    )
    .unwrap_err();
    assert_eq!(
        error.code(),
        -32044,
        "plain backends report unsupported: {error}"
    );
}
