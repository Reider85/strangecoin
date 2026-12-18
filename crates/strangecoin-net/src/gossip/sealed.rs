//! Sealed-envelope gossip codec (S5-core-P04, ADR-0040 / SCIP-0005).
//!
//! Pure byte shuffling over the canonical core envelope codec: no clock, no
//! RNG, no I/O. The [ADR-0040] open prefix is the AEAD AAD, so a tampered fee
//! bid is rejected by the decryption path, not by this parser.

pub use strangecoin_core::mempool::encrypted::SealedTx;
use strangecoin_core::mempool::encrypted::{
    deserialize_sealed_envelope, serialize_sealed_envelope,
};

use crate::error::NetError;
pub use crate::protocol::MSG_SEALED_TX;

/// Encode one sealed transaction as `MSG_SEALED_TX [0x19] || envelope`.
pub fn encode_sealed_tx(sealed: &SealedTx) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 89 + sealed.ciphertext.len());
    out.push(MSG_SEALED_TX);
    out.extend_from_slice(&serialize_sealed_envelope(sealed));
    out
}

/// Parse the wire payload. Oversize / truncated / wrong-version envelopes are
/// fail-closed; the caller scores them as protocol violations (ADR-0040 §3).
pub fn parse_sealed_tx(bytes: &[u8]) -> Result<SealedTx, NetError> {
    if bytes.first().copied() != Some(MSG_SEALED_TX) {
        return Err(NetError::Protocol("sealed tx: wrong tag".to_string()));
    }
    deserialize_sealed_envelope(&bytes[1..])
        .map_err(|err| NetError::Protocol(format!("sealed tx: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::mempool::encrypted::seal_transaction;
    use strangecoin_core::Transaction;

    fn sample() -> SealedTx {
        let mut tx = Transaction::transfer("rsc1a", "rsc1b", 7, 1, 3);
        *tx.signature_mut() = vec![1u8; 65];
        seal_transaction(&tx, &[9u8; 32], [2u8; 32]).unwrap()
    }

    #[test]
    fn sealed_gossip_codec_roundtrip() {
        let sealed = sample();
        let bytes = encode_sealed_tx(&sealed);
        assert_eq!(bytes[0], MSG_SEALED_TX);
        assert_eq!(parse_sealed_tx(&bytes).unwrap(), sealed);
    }

    #[test]
    fn malformed_tag_and_truncated_payload_fail_closed() {
        assert!(parse_sealed_tx(&[0x08, 0, 0, 0]).is_err());
        assert!(parse_sealed_tx(&[MSG_SEALED_TX, 1, 2, 3]).is_err());
    }
}
