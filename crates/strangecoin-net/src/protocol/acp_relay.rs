//! Relayed ACP wire codec (S5-acp-P01, ADR-0034).
//!
//! Tag `0x1A` (`ACP_RELAY`) carries one byte-identical signed ACP envelope
//! plus an outer transport path:
//!
//! ```text
//! [0x1A][u16 BE inner_len][inner AcpEnvelope wire bytes][u8 path_len]
//!       [path_len × NodeId (32-byte digest)][u8 hop_limit]
//! ```
//!
//! The inner bytes are the output of `AcpEnvelope::encode_wire()` — the source
//! signature is preserved verbatim and never re-signed. Path entries are
//! authenticated Noise `NodeId`s (not agent ids): they are what peer scoring
//! can penalize. Every length is checked **before** allocation (invariant
//! #16), the decoder requires canonical re-encode equality (ADR-0040
//! `encrypted.rs` precedent) and rejects duplicate path entries (loops).
//! No clock, no RNG — all functions are pure byte transformations.

use super::acp::{AcpEnvelope, MAX_ACP_ENVELOPE};
use crate::error::NetError;
use crate::noise::NodeId;
use std::fmt;

/// First free wire tag after snapshot (`0x12..=0x14`), witness (`0x15..=0x18`)
/// and sealed tx (`0x19`). The prompt's "next after `0x11`" was stale — see
/// ADR-0034 §Numbering FBP.
pub const MSG_ACP_RELAY: u8 = 0x1A;

/// Maximum number of transport hops in `relay_path` (ADR-0034 §2).
pub const MAX_ACP_RELAY_PATH: usize = 3;

/// `u16 BE` inner length caps the inner wire frame; a full ACP envelope
/// (`tag + 64 KiB JSON`) cannot exceed this, so oversize frames fail closed.
pub const MAX_ACP_RELAY_INNER: usize = u16::MAX as usize;

/// `[tag][u16 len][u8 path_len][u8 hop_limit]`.
pub const ACP_RELAY_FIXED_OVERHEAD: usize = 1 + 2 + 1 + 1;

/// Absolute cap on one relay frame, well below `MAX_MESSAGE_SIZE` (32 MiB).
pub const MAX_ACP_RELAY_FRAME: usize =
    ACP_RELAY_FIXED_OVERHEAD + MAX_ACP_RELAY_INNER + MAX_ACP_RELAY_PATH * 32;

/// One parsed relay frame. `inner_frame` stays byte-identical to the signed
/// envelope produced by `AcpEnvelope::encode_wire()`; it can be handed
/// directly to `AcpHandler::handle()` on the final recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayFrame {
    pub inner_frame: Vec<u8>,
    pub path: Vec<NodeId>,
    pub hop_limit: u8,
}

/// Typed decode failures so the dispatch layer can charge the right scoring
/// class (ADR-0034 §7) instead of guessing from an error string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayDecodeError {
    /// Bad tag, truncated body, declared-length mismatch or bad inner codec.
    Malformed,
    /// Inner or total frame exceeds the bounds checked before allocation.
    Oversize,
    /// A `NodeId` occurs twice in `relay_path` (loop).
    LoopInPath,
    /// Re-encoding the parsed frame does not reproduce the input bytes.
    NonCanonical,
}

impl fmt::Display for RelayDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            RelayDecodeError::Malformed => "malformed relay frame",
            RelayDecodeError::Oversize => "relay frame exceeds cap",
            RelayDecodeError::LoopInPath => "relay path loop",
            RelayDecodeError::NonCanonical => "non-canonical relay frame",
        };
        f.write_str(text)
    }
}

impl From<RelayDecodeError> for NetError {
    fn from(err: RelayDecodeError) -> Self {
        NetError::Protocol(err.to_string())
    }
}

/// Pure loop detector over the transport path (also used by the dispatcher
/// before forwarding). `NodeId` is `Ord`, so the check is deterministic.
pub fn path_has_loop(path: &[NodeId]) -> bool {
    path.iter()
        .enumerate()
        .any(|(i, node)| path[..i].contains(node))
}

/// Build a relay frame around an already-signed ACP envelope.
///
/// `inner_frame` must be the exact `AcpEnvelope::encode_wire()` output; its
/// signature is checked only against the bytes (not recomputed) so the source
/// signature is preserved end-to-end.
pub fn encode_relay(
    inner_frame: &[u8],
    path: &[NodeId],
    hop_limit: u8,
) -> Result<Vec<u8>, NetError> {
    if inner_frame.is_empty() || inner_frame.len() > MAX_ACP_RELAY_INNER {
        return Err(RelayDecodeError::Oversize.into());
    }
    if inner_frame.len().saturating_sub(1) > MAX_ACP_ENVELOPE {
        return Err(RelayDecodeError::Oversize.into());
    }
    if path.len() > MAX_ACP_RELAY_PATH {
        return Err(RelayDecodeError::Oversize.into());
    }
    if path_has_loop(path) {
        return Err(RelayDecodeError::LoopInPath.into());
    }
    // Accept only a canonical inner ACP wire frame (tag ↔ kind ↔ bytes).
    let envelope = AcpEnvelope::decode_wire(inner_frame)?;
    if envelope.encode_wire() != inner_frame {
        return Err(RelayDecodeError::NonCanonical.into());
    }
    let mut out =
        Vec::with_capacity(ACP_RELAY_FIXED_OVERHEAD + inner_frame.len() + path.len() * 32);
    out.push(MSG_ACP_RELAY);
    out.extend_from_slice(&(inner_frame.len() as u16).to_be_bytes());
    out.extend_from_slice(inner_frame);
    out.push(path.len() as u8);
    for node in path {
        out.extend_from_slice(node.as_bytes());
    }
    out.push(hop_limit);
    Ok(out)
}

/// Parse and canonicalize-check a relay frame. The inner source signature is
/// verified later by `AcpHandler::validate_relay_frame` (authenticity before
/// any state effect, ADR-0030 §Pipeline).
pub fn decode_relay(bytes: &[u8]) -> Result<RelayFrame, RelayDecodeError> {
    if bytes.len() < ACP_RELAY_FIXED_OVERHEAD {
        return Err(RelayDecodeError::Malformed);
    }
    if bytes.len() > MAX_ACP_RELAY_FRAME {
        return Err(RelayDecodeError::Oversize);
    }
    if bytes[0] != MSG_ACP_RELAY {
        return Err(RelayDecodeError::Malformed);
    }
    let inner_len = u16::from_be_bytes([bytes[1], bytes[2]]) as usize;
    if inner_len == 0 || inner_len > MAX_ACP_RELAY_INNER {
        return Err(RelayDecodeError::Oversize);
    }
    let path_len_offset = 3 + inner_len;
    if path_len_offset >= bytes.len() {
        return Err(RelayDecodeError::Malformed);
    }
    let path_len = bytes[path_len_offset] as usize;
    if path_len > MAX_ACP_RELAY_PATH {
        return Err(RelayDecodeError::Oversize);
    }
    let expected = ACP_RELAY_FIXED_OVERHEAD + inner_len + path_len * 32;
    if bytes.len() != expected {
        return Err(RelayDecodeError::Malformed);
    }
    let path_start = path_len_offset + 1;
    let mut path = Vec::with_capacity(path_len);
    for chunk in bytes[path_start..path_start + path_len * 32]
        .as_chunks::<32>()
        .0
    {
        let mut digest = [0u8; 32];
        digest.copy_from_slice(chunk);
        path.push(NodeId::from_digest_bytes(digest));
    }
    if path_has_loop(&path) {
        return Err(RelayDecodeError::LoopInPath);
    }
    let hop_limit = bytes[bytes.len() - 1];
    let frame = RelayFrame {
        inner_frame: bytes[3..path_len_offset].to_vec(),
        path,
        hop_limit,
    };
    if encode_relay(&frame.inner_frame, &frame.path, frame.hop_limit)
        .map_err(|_| RelayDecodeError::NonCanonical)?
        != bytes
    {
        return Err(RelayDecodeError::NonCanonical);
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::acp::{AcpMessage, AcpNegotiate, AgentId, MSG_ACP_NEGOTIATE};

    fn keypair(seed: [u8; 32]) -> (secp256k1::SecretKey, AgentId) {
        let sk = secp256k1::SecretKey::from_slice(&seed).expect("fixed seed");
        let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &sk);
        (sk, AgentId(pk.serialize()))
    }

    fn sample_inner() -> Vec<u8> {
        let (secret, sender) = keypair([7u8; 32]);
        let (_, peer) = keypair([8u8; 32]);
        let envelope = AcpEnvelope::sign(
            AcpMessage::Negotiate(AcpNegotiate {
                agent_id_a: sender,
                agent_id_b: peer,
                agent_nonce: 1,
                task_spec: serde_json::json!({"task": "relay"}),
                quote: None,
            }),
            sender,
            &secret,
        )
        .unwrap();
        envelope.encode_wire()
    }

    fn node(byte: u8) -> NodeId {
        NodeId::from_digest_bytes([byte; 32])
    }

    #[test]
    fn relay_frame_roundtrips_byte_identically() {
        let inner = sample_inner();
        assert_eq!(inner[0], MSG_ACP_NEGOTIATE);
        let bytes = encode_relay(&inner, &[node(1), node(2)], 2).unwrap();
        assert_eq!(bytes[0], MSG_ACP_RELAY);
        let decoded = decode_relay(&bytes).unwrap();
        assert_eq!(decoded.inner_frame, inner);
        assert_eq!(decoded.path, vec![node(1), node(2)]);
        assert_eq!(decoded.hop_limit, 2);
        assert_eq!(
            encode_relay(&decoded.inner_frame, &decoded.path, decoded.hop_limit).unwrap(),
            bytes
        );
    }

    #[test]
    fn loop_oversize_truncated_and_tampered_frames_fail_closed() {
        let inner = sample_inner();
        assert_eq!(
            encode_relay(&inner, &[node(1), node(1)], 3)
                .unwrap_err()
                .to_string(),
            "protocol error: relay path loop"
        );
        let bytes = encode_relay(&inner, &[node(1)], 1).unwrap();
        assert_eq!(
            decode_relay(&bytes[..bytes.len() - 1]).unwrap_err(),
            RelayDecodeError::Malformed
        );
        let mut huge = vec![0u8; MAX_ACP_RELAY_FRAME + 1];
        huge[0] = MSG_ACP_RELAY;
        assert_eq!(decode_relay(&huge).unwrap_err(), RelayDecodeError::Oversize);
        let mut bad_len = bytes.clone();
        bad_len[1] = 0xFF;
        bad_len[2] = 0xFF;
        assert_eq!(
            decode_relay(&bad_len).unwrap_err(),
            RelayDecodeError::Malformed
        );
        // Decode-side loop detection: re-encode a two-entry path with a duplicate.
        let mut framed = encode_relay(&inner, &[node(1)], 1).unwrap();
        let hop = framed.pop().expect("hop byte");
        let path_len_at = 3 + inner.len();
        framed[path_len_at] = 2;
        framed.extend_from_slice(node(1).as_bytes());
        framed.push(hop);
        assert_eq!(
            decode_relay(&framed).unwrap_err(),
            RelayDecodeError::LoopInPath
        );
        let mut tampered = bytes.clone();
        tampered[3] = 0xFF; // invalid inner ACP tag
        assert_eq!(
            decode_relay(&tampered).unwrap_err(),
            RelayDecodeError::NonCanonical
        );
    }

    #[test]
    fn wire_registry_capability_and_rate_bucket_are_wired() {
        assert!(crate::protocol::is_known_tag(MSG_ACP_RELAY));
        assert_eq!(MSG_ACP_RELAY, 0x1A);
        assert_eq!(crate::protocol::hello::Capability::AcpRelay.bit(), 0x100);
        assert_eq!(
            crate::protocol::hello::Capability::AcpRelayRecipient.bit(),
            0x200
        );
        let cfg = crate::rate_limiter::RateLimitConfig::default();
        assert_eq!(cfg.acp_relay, crate::rate_limiter::BucketSpec::new(100, 10));
        let now = std::time::Instant::now();
        let mut wide = cfg.clone();
        wide.main = crate::rate_limiter::BucketSpec::new(100_000, 10_000);
        let mut flood = crate::rate_limiter::PeerRateLimiter::new(&wide, now);
        let mut over = false;
        for _ in 0..1500 {
            if flood
                .check_rate_at(now, crate::rate_limiter::MessageType::AcpRelay)
                .is_err()
            {
                over = true;
                break;
            }
        }
        assert!(over, "relay bucket must bound relay spam");
        assert!(
            flood
                .check_rate_at(now, crate::rate_limiter::MessageType::AcpNegotiate)
                .is_ok(),
            "relay spam must not displace direct ACP traffic"
        );
    }

    #[test]
    fn path_and_hop_limits_are_bounded() {
        let inner = sample_inner();
        let path: Vec<NodeId> = (1..=4u8).map(node).collect();
        assert_eq!(
            encode_relay(&inner, &path, 3).unwrap_err().to_string(),
            "protocol error: relay frame exceeds cap"
        );
        assert!(encode_relay(&inner, &path[..3], 0).is_ok());
    }
}
