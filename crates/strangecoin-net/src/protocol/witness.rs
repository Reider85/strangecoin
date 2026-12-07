use crate::error::NetError;
use strangecoin_core::state::witness::{
    deserialize_state_witness, serialize_state_witness, StateWitness,
};

/// Witness relay tags (S4-res-P02, ADR-0024 Amendment D). They follow the
/// snapshot tags `0x12..=0x14` introduced by S4-res-P01.
pub const MSG_GET_WITNESS: u8 = 0x15;
pub const MSG_WITNESS: u8 = 0x16;

const GET_WITNESS_LEN: usize = 1 + 4 + 32;
const WITNESS_OVERHEAD: usize = 1 + 4 + 32 + 4;

/// A canonical v1 witness body (hundreds of 256-sibling SMT proofs for a
/// typical transfer block) stays far below the block wire cap. This bound is
/// checked before any body allocation.
pub const MAX_WITNESS_WIRE_LEN: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessRequest {
    pub network_id: u32,
    pub block_hash: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WitnessMsg {
    pub network_id: u32,
    pub block_hash: [u8; 32],
    pub witness: Vec<u8>,
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn take_u32(bytes: &[u8], offset: usize) -> Result<u32, NetError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| NetError::Protocol("witness message truncated".to_string()))?;
    Ok(u32::from_be_bytes(slice.try_into().map_err(|_| {
        NetError::Protocol("witness u32 decode failed".to_string())
    })?))
}

fn take_hash32(bytes: &[u8], offset: usize) -> Result<[u8; 32], NetError> {
    let slice = bytes
        .get(offset..offset + 32)
        .ok_or_else(|| NetError::Protocol("witness block hash truncated".to_string()))?;
    slice
        .try_into()
        .map_err(|_| NetError::Protocol("witness block hash decode failed".to_string()))
}

pub fn encode_get_witness(request: &WitnessRequest) -> Vec<u8> {
    let mut out = Vec::with_capacity(GET_WITNESS_LEN);
    out.push(MSG_GET_WITNESS);
    put_u32(&mut out, request.network_id);
    out.extend_from_slice(&request.block_hash);
    out
}

pub fn parse_get_witness(bytes: &[u8]) -> Result<WitnessRequest, NetError> {
    if bytes.len() != GET_WITNESS_LEN {
        return Err(NetError::Protocol(format!(
            "GET_WITNESS length {} != {GET_WITNESS_LEN}",
            bytes.len()
        )));
    }
    Ok(WitnessRequest {
        network_id: take_u32(bytes, 1)?,
        block_hash: take_hash32(bytes, 5)?,
    })
}

pub fn encode_witness(message: &WitnessMsg) -> Result<Vec<u8>, NetError> {
    if message.witness.is_empty() || message.witness.len() > MAX_WITNESS_WIRE_LEN {
        return Err(NetError::Protocol(
            "WITNESS body length out of range".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(WITNESS_OVERHEAD + message.witness.len());
    out.push(MSG_WITNESS);
    put_u32(&mut out, message.network_id);
    out.extend_from_slice(&message.block_hash);
    put_u32(&mut out, message.witness.len() as u32);
    out.extend_from_slice(&message.witness);
    Ok(out)
}

pub fn parse_witness(bytes: &[u8]) -> Result<WitnessMsg, NetError> {
    if bytes.len() <= WITNESS_OVERHEAD || bytes.len() > WITNESS_OVERHEAD + MAX_WITNESS_WIRE_LEN {
        return Err(NetError::Protocol(
            "WITNESS length out of range".to_string(),
        ));
    }
    let declared = take_u32(bytes, WITNESS_OVERHEAD - 4)? as usize;
    if declared == 0
        || declared > MAX_WITNESS_WIRE_LEN
        || bytes.len() != WITNESS_OVERHEAD + declared
    {
        return Err(NetError::Protocol(
            "WITNESS declared length mismatch".to_string(),
        ));
    }
    let message = WitnessMsg {
        network_id: take_u32(bytes, 1)?,
        block_hash: take_hash32(bytes, 5)?,
        witness: bytes[WITNESS_OVERHEAD..].to_vec(),
    };
    encode_witness(&message)?;
    Ok(message)
}

/// Reception-side envelope check: network id, requested hash and the canonical
/// v1 witness codec must all agree before the body is handed to the stateless
/// verifier. A decoder failure stays a typed protocol error — never a silent
/// fallback to trusting the body.
pub fn check_witness_frame(
    message: &WitnessMsg,
    expected_network_id: u32,
    expected_block_hash: &[u8; 32],
) -> Result<StateWitness, NetError> {
    if message.network_id != expected_network_id {
        return Err(NetError::Protocol(
            "witness network id mismatch".to_string(),
        ));
    }
    if &message.block_hash != expected_block_hash {
        return Err(NetError::Protocol(
            "witness block hash mismatch".to_string(),
        ));
    }
    deserialize_state_witness(&message.witness)
        .map_err(|err| NetError::Protocol(format!("witness v1 decode failed: {err}")))
}

/// Canonical body bytes for the serving side (pure, no state access).
pub fn witness_body(witness: &StateWitness) -> Vec<u8> {
    serialize_state_witness(witness)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> WitnessRequest {
        WitnessRequest {
            network_id: 3,
            block_hash: [7u8; 32],
        }
    }

    #[test]
    fn get_witness_round_trip_and_strict_length() {
        let bytes = encode_get_witness(&request());
        assert_eq!(bytes.len(), GET_WITNESS_LEN);
        assert_eq!(parse_get_witness(&bytes).unwrap(), request());
        assert!(parse_get_witness(&bytes[..bytes.len() - 1]).is_err());
        let mut trailing = bytes;
        trailing.push(0);
        assert!(parse_get_witness(&trailing).is_err());
    }

    #[test]
    fn witness_round_trip_rejects_truncation_and_bad_ids() {
        let message = WitnessMsg {
            network_id: 3,
            block_hash: [9u8; 32],
            witness: b"not-a-valid-witness".to_vec(),
        };
        let bytes = encode_witness(&message).unwrap();
        assert_eq!(parse_witness(&bytes).unwrap(), message);
        assert!(parse_witness(&bytes[..bytes.len() - 1]).is_err());
        let parsed = parse_witness(&bytes).unwrap();
        assert!(check_witness_frame(&parsed, 3, &[9u8; 32]).is_err());
        assert!(check_witness_frame(&parsed, 2, &[9u8; 32]).is_err());
        assert!(check_witness_frame(&parsed, 3, &[1u8; 32]).is_err());
    }

    #[test]
    fn oversize_witness_is_rejected_before_allocation() {
        let message = WitnessMsg {
            network_id: 3,
            block_hash: [0u8; 32],
            witness: vec![0u8; MAX_WITNESS_WIRE_LEN + 1],
        };
        assert!(encode_witness(&message).is_err());
    }
}
