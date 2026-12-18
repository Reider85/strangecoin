//! Sealed-transaction relay wire codec (S5-core-P04, ADR-0040 §5).
//!
//! Tag `0x19` (`SEALED_TX`) carries one canonical sealed envelope:
//! `[tag 0x19][u32 BE body length][canonical signed Transaction::Sealed]`.
//! Size bounds are checked before allocation (invariant #16); the decoder
//! requires the canonical re-encode to match byte-for-byte and routes every
//! failure to a typed protocol error (peer scoring handles the penalty).

use crate::error::NetError;
use strangecoin_core::mempool::encrypted::{
    decode_sealed_envelope, EncryptedError, MAX_SEALED_CIPHERTEXT,
};
use strangecoin_core::serialize::serialize_transaction_signed;
use strangecoin_core::types::{SealedTx, Transaction};

/// First wire tag after the Stage 4 witness range (`0x15..=0x18`).
pub const MSG_SEALED_TX: u8 = 0x19;

/// `[tag][u32 len]`.
pub const SEALED_TX_OVERHEAD: usize = 1 + 4;

/// Maximum canonical envelope body: open part + ciphertext + length fields
/// (fits inside `MAX_TX_SIZE`, `256 KiB`).
pub const MAX_SEALED_BODY: usize = crate::protocol::MAX_TX_SIZE;

pub fn encode_sealed_tx(sealed: &SealedTx) -> Result<Vec<u8>, NetError> {
    let body = serialize_transaction_signed(&Transaction::Sealed(sealed.clone()));
    if body.len() > MAX_SEALED_BODY {
        return Err(NetError::Protocol(
            "sealed envelope exceeds MAX_TX_SIZE".to_string(),
        ));
    }
    // Also validates the envelope caps (fail-closed, no silent oversize).
    decode_sealed_envelope(&body)
        .map_err(|err| NetError::Protocol(format!("sealed envelope invalid: {err}")))?;
    let mut out = Vec::with_capacity(SEALED_TX_OVERHEAD + body.len());
    out.push(MSG_SEALED_TX);
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn parse_sealed_tx(bytes: &[u8]) -> Result<SealedTx, NetError> {
    if bytes.len() <= SEALED_TX_OVERHEAD || bytes.len() > SEALED_TX_OVERHEAD + MAX_SEALED_BODY {
        return Err(NetError::Protocol(
            "SEALED_TX length out of range".to_string(),
        ));
    }
    if bytes[0] != MSG_SEALED_TX {
        return Err(NetError::Protocol("SEALED_TX tag mismatch".to_string()));
    }
    let declared = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
    if declared != bytes.len() - SEALED_TX_OVERHEAD {
        return Err(NetError::Protocol(
            "SEALED_TX declared length mismatch".to_string(),
        ));
    }
    let body = &bytes[SEALED_TX_OVERHEAD..];
    let sealed = decode_sealed_envelope(body)
        .map_err(|err| NetError::Protocol(format!("sealed envelope decode: {err}")))?;
    if sealed.ciphertext.len() > MAX_SEALED_CIPHERTEXT {
        return Err(NetError::Protocol(
            "sealed ciphertext exceeds cap".to_string(),
        ));
    }
    // Canonical re-encode: reject any accepted-but-non-canonical input.
    if serialize_transaction_signed(&Transaction::Sealed(sealed.clone())) != body {
        return Err(NetError::Protocol(
            "non-canonical sealed envelope encoding".to_string(),
        ));
    }
    Ok(sealed)
}

/// Map a core envelope failure to the net protocol taxonomy (typed, never a
/// panic). Used by connection loops before handing the envelope to the pool.
pub fn sealed_error_to_protocol(err: &EncryptedError) -> NetError {
    NetError::Protocol(format!("sealed envelope: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::mempool::encrypted::seal_transaction;
    use strangecoin_core::types::Transaction;

    const CHAIN: u32 = 3;

    fn sample() -> SealedTx {
        let mut tx = Transaction::transfer("alice", "bob", 10, 1, CHAIN);
        if let Transaction::Transfer(ref mut t) = tx {
            t.max_fee_per_gas = 100;
            t.max_priority_fee_per_gas = 5;
        }
        *tx.signature_mut() = vec![7; 65];
        seal_transaction(&tx, &[3u8; 32], [9u8; 32]).unwrap()
    }

    #[test]
    fn sealed_tx_roundtrips_byte_identically() {
        let sealed = sample();
        let bytes = encode_sealed_tx(&sealed).unwrap();
        assert_eq!(bytes[0], MSG_SEALED_TX);
        let decoded = parse_sealed_tx(&bytes).unwrap();
        assert_eq!(decoded, sealed);
        assert_eq!(encode_sealed_tx(&decoded).unwrap(), bytes);
    }

    #[test]
    fn wire_registry_capability_and_rate_bucket_are_wired() {
        assert!(crate::protocol::is_known_tag(MSG_SEALED_TX));
        assert_eq!(MSG_SEALED_TX, 0x19);
        assert_eq!(
            crate::protocol::hello::Capability::EncryptedMempool.bit(),
            0x80
        );
        // Separate rate-limit bucket from TX (ADR-0040 §5): default capacity
        // 1000 / refill 100 per second, consumed independently of `Tx`.
        let cfg = crate::rate_limiter::RateLimitConfig::default();
        assert_eq!(
            cfg.encrypted_tx,
            crate::rate_limiter::BucketSpec::new(1000, 100)
        );
        let now = std::time::Instant::now();
        let mut rl = crate::rate_limiter::PeerRateLimiter::new(&cfg, now);
        assert!(rl
            .check_rate(crate::rate_limiter::MessageType::SealedTx)
            .is_ok());
        assert!(rl
            .check_rate_at(now, crate::rate_limiter::MessageType::Tx)
            .is_ok());
        // A sealed-envelope flood exhausts the dedicated sealed sub-bucket
        // without consuming the plain TX sub-bucket (main bucket kept large
        // for the check; ADR-0023 keeps the shared main bucket by design).
        let mut wide = cfg.clone();
        wide.main = crate::rate_limiter::BucketSpec::new(100_000, 10_000);
        let mut flood = crate::rate_limiter::PeerRateLimiter::new(&wide, now);
        let mut over = false;
        for _ in 0..1500 {
            if flood
                .check_rate_at(now, crate::rate_limiter::MessageType::SealedTx)
                .is_err()
            {
                over = true;
                break;
            }
        }
        assert!(over, "sealed bucket must bound the spam");
        assert!(
            flood
                .check_rate_at(now, crate::rate_limiter::MessageType::Tx)
                .is_ok(),
            "sealed spam must not displace plain TX traffic"
        );
    }

    #[test]
    fn malformed_oversize_and_noncanonical_frames_fail_closed() {
        let sealed = sample();
        let bytes = encode_sealed_tx(&sealed).unwrap();
        assert!(parse_sealed_tx(&bytes[..3]).is_err());
        let mut bad_tag = bytes.clone();
        bad_tag[0] = 0x18;
        assert!(parse_sealed_tx(&bad_tag).is_err());
        let mut bad_len = bytes.clone();
        bad_len[4] ^= 1;
        assert!(parse_sealed_tx(&bad_len).is_err());
        // Trailing byte breaks declared length.
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(parse_sealed_tx(&trailing).is_err());
        // Oversize declared length is rejected before any allocation.
        let mut huge = vec![MSG_SEALED_TX];
        huge.extend_from_slice(&(MAX_SEALED_BODY as u32 + 1).to_be_bytes());
        assert!(parse_sealed_tx(&huge).is_err());
        // Payload bit flip in the ciphertext breaks canonical decode/AEAD cap
        // or re-encode equality (never silently accepted).
        let mut tampered = bytes.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(parse_sealed_tx(&tampered).is_err());
    }
}
