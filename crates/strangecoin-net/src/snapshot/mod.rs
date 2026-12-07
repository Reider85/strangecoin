use crate::error::NetError;
use crate::noise::NoiseTransport;
use crate::protocol::snapshot::{
    chunk_total_len, encode_snapshot_chunk, encode_snapshot_header, MAX_SNAPSHOT_CHUNKS,
    MAX_SNAPSHOT_CHUNK_PAYLOAD, MAX_SNAPSHOT_TOTAL, MSG_SNAPSHOT_CHUNK, MSG_SNAPSHOT_HEADER,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub mod client;

pub trait SnapshotSource: Send + Sync {
    fn snapshot_bytes(&self, network_id: u32) -> Option<Vec<u8>>;
}

pub async fn serve_snapshot<W: AsyncWriteExt + Unpin>(
    transport: &mut NoiseTransport,
    write: &mut W,
    bytes: &[u8],
    network_id: u32,
) -> Result<(), NetError> {
    if bytes.len() > MAX_SNAPSHOT_TOTAL {
        return Err(NetError::Protocol("snapshot exceeds total cap".to_string()));
    }
    let chunk_count = chunk_total_len(bytes.len());
    if chunk_count == 0 || chunk_count > MAX_SNAPSHOT_CHUNKS {
        return Err(NetError::Protocol(
            "snapshot chunk count out of range".to_string(),
        ));
    }
    let header = encode_snapshot_header(&crate::protocol::snapshot::SnapshotHeaderMsg {
        network_id,
        total_len: bytes.len() as u64,
        chunk_count,
        header: bytes[..crate::protocol::snapshot::SNAPSHOT_HEADER_WIRE_LEN].to_vec(),
    })?;
    send_frame(transport, write, &header).await?;
    for (index, part) in bytes.chunks(MAX_SNAPSHOT_CHUNK_PAYLOAD).enumerate() {
        let frame = encode_snapshot_chunk(&crate::protocol::snapshot::SnapshotChunkMsg {
            network_id,
            index: index as u32,
            total: chunk_count,
            payload: part.to_vec(),
        })?;
        send_frame(transport, write, &frame).await?;
    }
    Ok(())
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

pub fn is_snapshot_tag(tag: u8) -> bool {
    tag == MSG_SNAPSHOT_HEADER || tag == MSG_SNAPSHOT_CHUNK
}
