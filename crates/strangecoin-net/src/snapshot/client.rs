use crate::error::NetError;
use crate::noise::{NodeId, NodeKeypair, NoiseHandshake};
use crate::peer::manager::{drive_initiator_handshake, read_hello_frame};
use crate::peer::scoring::SnapshotViolation;
use crate::peer::PeerManager;
use crate::protocol::hello::{Capability, Hello};
use crate::protocol::snapshot::{
    check_snapshot_header, encode_get_snapshot, parse_snapshot_chunk, parse_snapshot_header,
    SnapshotCommitment, MAX_SNAPSHOT_CHUNK_PAYLOAD, MAX_SNAPSHOT_TOTAL, MSG_SNAPSHOT_CHUNK,
    MSG_SNAPSHOT_HEADER,
};
use crate::rate_limiter::{MessageType, RateLimitError, RateLimiter};
use crate::snapshot::{recv_frame, send_frame};
use crate::sync::{SYNC_CONNECT_TIMEOUT, SYNC_IO_TIMEOUT};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::warn;

#[derive(Debug, Clone)]
pub struct FetchedSnapshot {
    pub header: SnapshotCommitment,
    pub bytes: Vec<u8>,
}

#[allow(clippy::too_many_arguments)]
pub async fn fetch_snapshot(
    addr: SocketAddr,
    network_id: u32,
    identity: &NodeKeypair,
    since_height: u64,
    reference_tip: u64,
    max_age_blocks: u64,
    rate_limiter: &RateLimiter,
    peer_manager: &PeerManager,
    peer_id: NodeId,
    shutdown: &Arc<AtomicBool>,
) -> Result<FetchedSnapshot, NetError> {
    let mut stream = timeout(SYNC_CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| NetError::Transport("snapshot connect timed out".to_string()))??;
    let mut handshake =
        NoiseHandshake::initiator(&identity.noise_static_private_key(), identity, None)?;
    timeout(
        SYNC_IO_TIMEOUT,
        drive_initiator_handshake(&mut handshake, &mut stream),
    )
    .await
    .map_err(|_| NetError::Transport("snapshot handshake timed out".to_string()))??;
    let (mut transport, _peer_node_id) = handshake.into_transport()?;

    let hello = Hello::new(
        network_id,
        Capability::Noise.bit() | Capability::Snapshot.bit(),
        since_height,
    );
    send_frame(&mut transport, &mut stream, &hello.encode()).await?;
    let peer_hello = read_hello_frame(&mut transport, &mut stream, network_id).await?;
    if peer_hello.capabilities & Capability::Snapshot.bit() == 0 {
        return Err(NetError::Peer(
            "peer does not advertise SNAPSHOT capability".to_string(),
        ));
    }

    if shutdown.load(Ordering::Relaxed) {
        return Err(NetError::Peer("shutdown during snapshot fetch".to_string()));
    }
    send_frame(
        &mut transport,
        &mut stream,
        &encode_get_snapshot(&crate::protocol::snapshot::SnapshotRequest {
            network_id,
            since_height,
        }),
    )
    .await?;

    let header_payload = timeout(SYNC_IO_TIMEOUT, recv_frame(&mut stream, &mut transport))
        .await
        .map_err(|_| NetError::Transport("snapshot header timed out".to_string()))??;
    if header_payload.first() != Some(&MSG_SNAPSHOT_HEADER) {
        peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::CorruptCommitment);
        return Err(NetError::Protocol(
            "expected SNAPSHOT_HEADER frame".to_string(),
        ));
    }
    let header_msg = parse_snapshot_header(&header_payload).inspect_err(|_| {
        peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::CorruptCommitment);
    })?;
    let commitment = check_snapshot_header(&header_msg, network_id, reference_tip, max_age_blocks)
        .inspect_err(|_| {
            peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::StaleHeader);
        })?;
    let total_len = header_msg.total_len as usize;
    if total_len > MAX_SNAPSHOT_TOTAL {
        return Err(NetError::Protocol("snapshot too large".to_string()));
    }

    let mut bytes = vec![0u8; total_len];
    let mut received = 0u32;
    while received < header_msg.chunk_count {
        if shutdown.load(Ordering::Relaxed) {
            return Err(NetError::Peer(
                "shutdown during snapshot chunks".to_string(),
            ));
        }
        match rate_limiter.check_rate(addr, MessageType::SnapshotChunk) {
            Ok(()) => {}
            Err(RateLimitError::Exceeded) | Err(RateLimitError::Ban) => {
                return Err(NetError::RateLimit(
                    "snapshot chunk bucket exhausted".to_string(),
                ));
            }
        }
        let payload = timeout(SYNC_IO_TIMEOUT, recv_frame(&mut stream, &mut transport))
            .await
            .map_err(|_| NetError::Transport("snapshot chunk timed out".to_string()))??;
        if payload.first() != Some(&MSG_SNAPSHOT_CHUNK) {
            peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::JunkChunk);
            return Err(NetError::Protocol(
                "expected SNAPSHOT_CHUNK frame".to_string(),
            ));
        }
        let chunk = parse_snapshot_chunk(&payload).inspect_err(|_| {
            peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::JunkChunk);
        })?;
        let expected_index = received;
        let last = header_msg.chunk_count - 1;
        let offset = expected_index as usize * MAX_SNAPSHOT_CHUNK_PAYLOAD;
        if chunk.index != expected_index
            || chunk.total != header_msg.chunk_count
            || chunk.network_id != network_id
            || offset + chunk.payload.len() > total_len
            || (expected_index < last && chunk.payload.len() != MAX_SNAPSHOT_CHUNK_PAYLOAD)
        {
            peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::JunkChunk);
            return Err(NetError::Protocol(
                "snapshot chunk index/size mismatch".to_string(),
            ));
        }
        bytes[offset..offset + chunk.payload.len()].copy_from_slice(&chunk.payload);
        received += 1;
    }

    if received != header_msg.chunk_count {
        return Err(NetError::Protocol(
            "snapshot chunk count mismatch".to_string(),
        ));
    }
    let header_bytes = &bytes[..crate::protocol::snapshot::SNAPSHOT_HEADER_WIRE_LEN];
    if header_msg.header != header_bytes {
        peer_manager.record_snapshot_violation(peer_id, SnapshotViolation::CorruptCommitment);
        return Err(NetError::Protocol(
            "snapshot header does not match body".to_string(),
        ));
    }
    warn!(
        peer = %addr,
        height = commitment.height,
        len = bytes.len(),
        "snapshot wire download complete; commitment verification is deferred to storage"
    );
    Ok(FetchedSnapshot {
        header: commitment,
        bytes,
    })
}
