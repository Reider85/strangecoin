//! State-witness relay (S4-res-P02, ADR-0024 Amendment D; v2 — S4-res-P03,
//! Amendment E).
//!
//! A full node serves canonical witnesses by block hash; a light peer requests
//! one over the Noise transport and verifies it statelessly against an
//! already-verified parent root. A witness is never a consensus input —
//! acceptance requires `verify_block_stateless` (v1) or
//! `verify_block_stateless_with_vm` (v2) to succeed (fail-closed).

use crate::error::NetError;
use crate::noise::NoiseTransport;
use crate::protocol::witness::{parse_witness, WitnessMsg, MSG_WITNESS, MSG_WITNESS_V2};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub mod client;

/// Server-side source of canonical witness bytes. `None` means the node
/// cannot serve this block — the client gets an honest typed error, never a
/// fabricated witness. The v2 method defaults to `None`: a v1-only source
/// must never answer a v2 request with v1 bytes (ADR-0024 Amendments D/E).
pub trait WitnessSource: Send + Sync {
    fn witness_bytes(&self, block_hash: &[u8; 32]) -> Option<Vec<u8>>;

    fn witness_v2_bytes(&self, _block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        None
    }
}

pub async fn serve_witness<W: AsyncWriteExt + Unpin>(
    transport: &mut NoiseTransport,
    write: &mut W,
    message: &WitnessMsg,
    network_id: u32,
) -> Result<(), NetError> {
    let body = &message.witness;
    if body.is_empty()
        || body.len() > crate::protocol::witness::MAX_WITNESS_WIRE_LEN
        || message.network_id != network_id
    {
        return Err(NetError::Protocol(
            "witness response out of range".to_string(),
        ));
    }
    let frame = crate::protocol::witness::encode_witness(message)?;
    send_frame(transport, write, &frame).await
}

pub async fn send_frame<W: AsyncWriteExt + Unpin>(
    transport: &mut NoiseTransport,
    write: &mut W,
    payload: &[u8],
) -> Result<(), NetError> {
    let mut frame = Vec::new();
    crate::protocol::encrypt_frame(transport, payload, &mut frame)?;
    write
        .write_all(&frame)
        .await
        .map_err(|err| NetError::Transport(err.to_string()))
}

pub async fn recv_frame<R: AsyncReadExt + Unpin>(
    read: &mut R,
    transport: &mut NoiseTransport,
) -> Result<Vec<u8>, NetError> {
    let body = crate::protocol::read_length_prefixed_async(read).await?;
    let mut raw = Vec::with_capacity(4 + body.len());
    raw.extend_from_slice(&(body.len() as u32).to_be_bytes());
    raw.extend_from_slice(&body);
    crate::protocol::decrypt_frame(transport, &raw)
}

pub fn is_witness_tag(tag: u8) -> bool {
    tag == MSG_WITNESS || tag == MSG_WITNESS_V2
}

/// Pure framing check used by the connection loop before serving.
pub fn parse_witness_request(
    bytes: &[u8],
) -> Result<crate::protocol::witness::WitnessRequest, NetError> {
    crate::protocol::witness::parse_get_witness(bytes)
}

/// Pure response decode used by tests and tooling.
pub fn decode_witness_response(bytes: &[u8]) -> Result<WitnessMsg, NetError> {
    parse_witness(bytes)
}
