//! S5-core-P04 / ADR-0040 §6: sealed-envelope wire surface.
//!
//! The ciphertext relay uses its own tag and capability; malformed envelopes
//! are protocol errors (peer penalty at the connection loop), never panics.

use strangecoin_core::mempool::encrypted::{derive_key, seal_transaction, SealedTx};
use strangecoin_core::Transaction;
use strangecoin_net::protocol::hello::{negotiate_capabilities, Capability};
use strangecoin_net::protocol::MSG_SEALED_TX;
use strangecoin_net::{
    announce_sealed_tx, GossipMessage, GossipState, NodeKeypair, PeerManager, PeerManagerConfig,
};

fn envelope() -> SealedTx {
    let tx = Transaction::transfer("sc1sender", "sc1receiver", 10, 1, 3);
    seal_transaction(&tx, &derive_key(&[9u8; 32]), [7u8; 32]).unwrap()
}

#[test]
fn sealed_wire_tag_and_codec_roundtrip() {
    let sealed = envelope();
    let wire = GossipMessage::SealedTx(sealed.clone()).encode().unwrap();
    assert_eq!(wire[0], MSG_SEALED_TX);
    assert_eq!(wire[0], 0x19);
    match GossipMessage::parse(&wire).unwrap() {
        GossipMessage::SealedTx(decoded) => assert_eq!(decoded, sealed),
        other => panic!("unexpected gossip message: {other:?}"),
    }
}

#[test]
fn malformed_sealed_envelope_is_a_protocol_error() {
    assert!(GossipMessage::parse(&[MSG_SEALED_TX, 1, 2, 3]).is_err());
    let mut wire = GossipMessage::SealedTx(envelope()).encode().unwrap();
    let last = wire.len() - 1;
    wire[last] ^= 0xff;
    // Wire decode only checks envelope shape; the AEAD tag is checked at the
    // reveal boundary, where a tampered ciphertext must fail closed.
    let GossipMessage::SealedTx(tampered) = GossipMessage::parse(&wire).unwrap() else {
        panic!("expected sealed envelope")
    };
    assert!(
        strangecoin_core::mempool::encrypted::open_sealed(&tampered, &derive_key(&[9u8; 32]))
            .is_err()
    );
}

#[test]
fn sealed_capability_is_negotiated_explicitly() {
    let local = Capability::EncryptedMempool.bit();
    let remote = Capability::EncryptedMempool.bit() | Capability::Erlay.bit();
    let negotiated = negotiate_capabilities(local, remote);
    assert_ne!(negotiated & Capability::EncryptedMempool.bit(), 0);
    assert_eq!(
        negotiate_capabilities(0, remote) & Capability::EncryptedMempool.bit(),
        0
    );
}

#[test]
fn announce_sealed_tx_is_noop_without_capable_peers() {
    let manager = PeerManager::new(
        PeerManagerConfig::default(),
        NodeKeypair::from_seed([3u8; 32]),
    );
    let mut state = GossipState::new();
    let sealed = envelope();
    let txid = strangecoin_core::serialize::txid(&Transaction::Sealed(sealed.clone()));
    assert_eq!(announce_sealed_tx(txid, &sealed, &manager, &mut state), 0);
}
