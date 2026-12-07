use crate::error::NetError;

pub const MSG_GET_SNAPSHOT: u8 = 0x12;
pub const MSG_SNAPSHOT_HEADER: u8 = 0x13;
pub const MSG_SNAPSHOT_CHUNK: u8 = 0x14;

pub const SNAPSHOT_HEADER_WIRE_LEN: usize = 117;
pub const SNAPSHOT_FORMAT_VERSION_V2: u8 = 2;
pub const SNAPSHOT_MAGIC: &[u8; 8] = b"SCSNAP01";
pub const MAX_SNAPSHOT_CHUNK_PAYLOAD: usize = 32 * 1024;
pub const MAX_SNAPSHOT_TOTAL: usize = 256 * 1024 * 1024;
pub const MAX_SNAPSHOT_CHUNKS: u32 = 8192;

const GET_LEN: usize = 1 + 4 + 8;
const HEADER_WIRE_OVERHEAD: usize = 1 + 4 + 8 + 4 + SNAPSHOT_HEADER_WIRE_LEN;
const CHUNK_WIRE_OVERHEAD: usize = 1 + 4 + 4 + 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRequest {
    pub network_id: u32,
    pub since_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotHeaderMsg {
    pub network_id: u32,
    pub total_len: u64,
    pub chunk_count: u32,
    pub header: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotChunkMsg {
    pub network_id: u32,
    pub index: u32,
    pub total: u32,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotCommitment {
    pub network_id: u32,
    pub height: u64,
    pub state_root: [u8; 32],
    pub block_hash: [u8; 32],
    pub receipts_root: [u8; 32],
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn take_u32(bytes: &[u8], offset: usize) -> Result<u32, NetError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| NetError::Protocol("snapshot message truncated".to_string()))?;
    Ok(u32::from_be_bytes(slice.try_into().map_err(|_| {
        NetError::Protocol("snapshot u32 decode failed".to_string())
    })?))
}

fn take_u64(bytes: &[u8], offset: usize) -> Result<u64, NetError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| NetError::Protocol("snapshot message truncated".to_string()))?;
    Ok(u64::from_be_bytes(slice.try_into().map_err(|_| {
        NetError::Protocol("snapshot u64 decode failed".to_string())
    })?))
}

pub fn encode_get_snapshot(request: &SnapshotRequest) -> Vec<u8> {
    let mut out = Vec::with_capacity(GET_LEN);
    out.push(MSG_GET_SNAPSHOT);
    put_u32(&mut out, request.network_id);
    put_u64(&mut out, request.since_height);
    out
}

pub fn parse_get_snapshot(bytes: &[u8]) -> Result<SnapshotRequest, NetError> {
    if bytes.len() != GET_LEN {
        return Err(NetError::Protocol(format!(
            "GET_SNAPSHOT length {} != {GET_LEN}",
            bytes.len()
        )));
    }
    Ok(SnapshotRequest {
        network_id: take_u32(bytes, 1)?,
        since_height: take_u64(bytes, 5)?,
    })
}

pub fn encode_snapshot_header(message: &SnapshotHeaderMsg) -> Result<Vec<u8>, NetError> {
    if message.header.len() != SNAPSHOT_HEADER_WIRE_LEN {
        return Err(NetError::Protocol(
            "SNAPSHOT_HEADER bad header length".to_string(),
        ));
    }
    let total = message.total_len as usize;
    if !(SNAPSHOT_HEADER_WIRE_LEN + 32..=MAX_SNAPSHOT_TOTAL).contains(&total) {
        return Err(NetError::Protocol(
            "SNAPSHOT_HEADER total length out of range".to_string(),
        ));
    }
    if message.chunk_count == 0 || message.chunk_count > MAX_SNAPSHOT_CHUNKS {
        return Err(NetError::Protocol(
            "SNAPSHOT_HEADER chunk count out of range".to_string(),
        ));
    }
    let max_bytes = u64::from(message.chunk_count) * MAX_SNAPSHOT_CHUNK_PAYLOAD as u64;
    if max_bytes < message.total_len {
        return Err(NetError::Protocol(
            "SNAPSHOT_HEADER chunk count too small".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(HEADER_WIRE_OVERHEAD);
    out.push(MSG_SNAPSHOT_HEADER);
    put_u32(&mut out, message.network_id);
    put_u64(&mut out, message.total_len);
    put_u32(&mut out, message.chunk_count);
    out.extend_from_slice(&message.header);
    Ok(out)
}

pub fn parse_snapshot_header(bytes: &[u8]) -> Result<SnapshotHeaderMsg, NetError> {
    if bytes.len() != HEADER_WIRE_OVERHEAD {
        return Err(NetError::Protocol(format!(
            "SNAPSHOT_HEADER length {} != {HEADER_WIRE_OVERHEAD}",
            bytes.len()
        )));
    }
    let message = SnapshotHeaderMsg {
        network_id: take_u32(bytes, 1)?,
        total_len: take_u64(bytes, 5)?,
        chunk_count: take_u32(bytes, 13)?,
        header: bytes[17..].to_vec(),
    };
    encode_snapshot_header(&message)?;
    Ok(message)
}

pub fn encode_snapshot_chunk(message: &SnapshotChunkMsg) -> Result<Vec<u8>, NetError> {
    if message.payload.is_empty() || message.payload.len() > MAX_SNAPSHOT_CHUNK_PAYLOAD {
        return Err(NetError::Protocol(
            "SNAPSHOT_CHUNK payload out of range".to_string(),
        ));
    }
    if message.total == 0 || message.total > MAX_SNAPSHOT_CHUNKS || message.index >= message.total {
        return Err(NetError::Protocol(
            "SNAPSHOT_CHUNK index out of range".to_string(),
        ));
    }
    let mut out = Vec::with_capacity(CHUNK_WIRE_OVERHEAD + message.payload.len());
    out.push(MSG_SNAPSHOT_CHUNK);
    put_u32(&mut out, message.network_id);
    put_u32(&mut out, message.index);
    put_u32(&mut out, message.total);
    out.extend_from_slice(&message.payload);
    Ok(out)
}

pub fn parse_snapshot_chunk(bytes: &[u8]) -> Result<SnapshotChunkMsg, NetError> {
    if bytes.len() <= CHUNK_WIRE_OVERHEAD
        || bytes.len() > CHUNK_WIRE_OVERHEAD + MAX_SNAPSHOT_CHUNK_PAYLOAD
    {
        return Err(NetError::Protocol(
            "SNAPSHOT_CHUNK length out of range".to_string(),
        ));
    }
    let message = SnapshotChunkMsg {
        network_id: take_u32(bytes, 1)?,
        index: take_u32(bytes, 5)?,
        total: take_u32(bytes, 9)?,
        payload: bytes[13..].to_vec(),
    };
    encode_snapshot_chunk(&message)?;
    Ok(message)
}

pub fn check_snapshot_header(
    message: &SnapshotHeaderMsg,
    expected_network_id: u32,
    reference_tip: u64,
    max_age_blocks: u64,
) -> Result<SnapshotCommitment, NetError> {
    let header = &message.header;
    if header.len() != SNAPSHOT_HEADER_WIRE_LEN {
        return Err(NetError::Protocol(
            "snapshot header wrong length".to_string(),
        ));
    }
    if &header[0..8] != SNAPSHOT_MAGIC {
        return Err(NetError::Protocol("snapshot header bad magic".to_string()));
    }
    if header[8] != SNAPSHOT_FORMAT_VERSION_V2 {
        return Err(NetError::Protocol(format!(
            "snapshot header unsupported version {} (regenerate snapshot)",
            header[8]
        )));
    }
    let network_id = take_u32(header, 9)?;
    if network_id != expected_network_id || message.network_id != expected_network_id {
        return Err(NetError::Protocol(format!(
            "snapshot header network id mismatch: {network_id} != {expected_network_id}"
        )));
    }
    let height = take_u64(header, 13)?;
    if height.saturating_add(max_age_blocks) < reference_tip {
        return Err(NetError::Protocol(format!(
            "snapshot stale: height {height} + {max_age_blocks} < tip {reference_tip}"
        )));
    }
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&header[21..53]);
    let block_hash = hash;
    let mut state_root = [0u8; 32];
    state_root.copy_from_slice(&header[53..85]);
    let mut receipts_root = [0u8; 32];
    receipts_root.copy_from_slice(&header[85..117]);
    Ok(SnapshotCommitment {
        network_id,
        height,
        state_root,
        block_hash,
        receipts_root,
    })
}

pub fn chunk_total_len(total_len: usize) -> u32 {
    total_len.div_ceil(MAX_SNAPSHOT_CHUNK_PAYLOAD) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_header() -> Vec<u8> {
        let mut h = Vec::with_capacity(SNAPSHOT_HEADER_WIRE_LEN);
        h.extend_from_slice(SNAPSHOT_MAGIC);
        h.push(SNAPSHOT_FORMAT_VERSION_V2);
        h.extend_from_slice(&3u32.to_be_bytes());
        h.extend_from_slice(&100u64.to_be_bytes());
        h.extend_from_slice(&[0x11; 32]);
        h.extend_from_slice(&[0x22; 32]);
        h.extend_from_slice(&[0x33; 32]);
        h
    }

    #[test]
    fn request_round_trip() {
        let req = SnapshotRequest {
            network_id: 3,
            since_height: 42,
        };
        let bytes = encode_get_snapshot(&req);
        assert_eq!(bytes[0], MSG_GET_SNAPSHOT);
        assert_eq!(parse_get_snapshot(&bytes).expect("parse"), req);
        assert!(parse_get_snapshot(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn header_round_trip_and_commitment() {
        let msg = SnapshotHeaderMsg {
            network_id: 3,
            total_len: 117 + 1000 + 32,
            chunk_count: chunk_total_len(117 + 1000 + 32),
            header: sample_header(),
        };
        let bytes = encode_snapshot_header(&msg).expect("encode");
        let parsed = parse_snapshot_header(&bytes).expect("parse");
        assert_eq!(parsed, msg);
        let commitment = check_snapshot_header(&parsed, 3, 1099, 1000).expect("commitment");
        assert_eq!(commitment.height, 100);
        assert_eq!(commitment.state_root, [0x22; 32]);
        assert!(check_snapshot_header(&parsed, 3, 1101, 1000).is_err());
        assert!(check_snapshot_header(&parsed, 1, 0, 1000).is_err());
    }

    #[test]
    fn chunk_round_trip_and_caps() {
        let msg = SnapshotChunkMsg {
            network_id: 3,
            index: 2,
            total: 3,
            payload: vec![7u8; 1024],
        };
        let bytes = encode_snapshot_chunk(&msg).expect("encode");
        assert_eq!(parse_snapshot_chunk(&bytes).expect("parse"), msg);
        let mut big = msg.clone();
        big.payload = vec![0u8; MAX_SNAPSHOT_CHUNK_PAYLOAD + 1];
        assert!(encode_snapshot_chunk(&big).is_err());
        let mut bad = msg;
        bad.index = 3;
        assert!(encode_snapshot_chunk(&bad).is_err());
    }

    #[test]
    fn malformed_header_is_rejected() {
        let mut header = sample_header();
        header[0] = b'X';
        let msg = SnapshotHeaderMsg {
            network_id: 3,
            total_len: 117 + 32,
            chunk_count: 1,
            header,
        };
        let parsed =
            parse_snapshot_header(&encode_snapshot_header(&msg).expect("encode")).expect("parse");
        assert!(check_snapshot_header(&parsed, 3, 0, 1000).is_err());
    }
}
