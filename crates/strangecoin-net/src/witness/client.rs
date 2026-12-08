use crate::error::NetError;
use crate::noise::{NodeId, NodeKeypair, NoiseHandshake};
use crate::peer::manager::{drive_initiator_handshake, read_hello_frame};
use crate::peer::scoring::WitnessViolation;
use crate::peer::PeerManager;
use crate::protocol::hello::{Capability, Hello};
use crate::protocol::witness::{
    check_witness_frame, check_witness_frame_v2, encode_get_witness, encode_get_witness_v2,
    parse_witness, WitnessMsg, MSG_WITNESS, MSG_WITNESS_V2,
};
use crate::rate_limiter::{MessageType, RateLimitError, RateLimiter};
use crate::sync::{SYNC_CONNECT_TIMEOUT, SYNC_IO_TIMEOUT};
use crate::witness::{recv_frame, send_frame};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use strangecoin_core::state::witness::{
    verify_block_stateless, verify_block_stateless_with_vm, StateWitness, StateWitnessV2,
};
use strangecoin_core::types::Block;
use strangecoin_core::VmExecutor;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::warn;

/// Fetch a canonical v1 witness for `block_hash` over a Noise session and
/// verify it statelessly against an already-verified parent root. Every
/// malformed/forged/failed body draws a `WitnessViolation` on the serving
/// peer (S4-res-P02 fail-closed contract); capability mismatch is an honest
/// typed error with no penalty.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_witness(
    addr: SocketAddr,
    network_id: u32,
    chain_id: u32,
    identity: &NodeKeypair,
    block_hash: [u8; 32],
    block: &Block,
    parent_state_root: &[u8; 32],
    rate_limiter: &RateLimiter,
    peer_manager: &PeerManager,
    peer_id: NodeId,
    shutdown: &Arc<AtomicBool>,
) -> Result<StateWitness, NetError> {
    let mut stream = timeout(SYNC_CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| NetError::Transport("witness connect timed out".to_string()))??;
    let mut handshake =
        NoiseHandshake::initiator(&identity.noise_static_private_key(), identity, None)?;
    timeout(
        SYNC_IO_TIMEOUT,
        drive_initiator_handshake(&mut handshake, &mut stream),
    )
    .await
    .map_err(|_| NetError::Transport("witness handshake timed out".to_string()))??;
    let (mut transport, _peer_node_id) = handshake.into_transport()?;

    let hello = Hello::new(
        network_id,
        Capability::Noise.bit() | Capability::Witness.bit(),
        0,
    );
    send_frame(&mut transport, &mut stream, &hello.encode()).await?;
    let peer_hello = read_hello_frame(&mut transport, &mut stream, network_id).await?;
    if peer_hello.capabilities & Capability::Witness.bit() == 0 {
        return Err(NetError::Peer(
            "peer does not advertise WITNESS capability".to_string(),
        ));
    }

    if shutdown.load(Ordering::Relaxed) {
        return Err(NetError::Peer("shutdown during witness fetch".to_string()));
    }
    match rate_limiter.check_rate(addr, MessageType::GetWitness) {
        Ok(()) => {}
        Err(RateLimitError::Exceeded) | Err(RateLimitError::Ban) => {
            return Err(NetError::RateLimit(
                "witness request bucket exhausted".to_string(),
            ));
        }
    }
    send_frame(
        &mut transport,
        &mut stream,
        &encode_get_witness(&crate::protocol::witness::WitnessRequest {
            network_id,
            block_hash,
        }),
    )
    .await?;

    match rate_limiter.check_rate(addr, MessageType::Witness) {
        Ok(()) => {}
        Err(RateLimitError::Exceeded) | Err(RateLimitError::Ban) => {
            return Err(NetError::RateLimit(
                "witness response bucket exhausted".to_string(),
            ));
        }
    }
    let payload = timeout(SYNC_IO_TIMEOUT, recv_frame(&mut stream, &mut transport))
        .await
        .map_err(|_| NetError::Transport("witness response timed out".to_string()))??;
    if payload.first() != Some(&MSG_WITNESS) {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Missing);
        return Err(NetError::Protocol("expected WITNESS frame".to_string()));
    }
    let message: WitnessMsg = parse_witness(&payload).inspect_err(|_| {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Malformed);
    })?;
    let witness = check_witness_frame(&message, network_id, &block_hash).inspect_err(|_| {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Malformed);
    })?;
    if let Err(err) = verify_block_stateless(parent_state_root, block, chain_id, &witness) {
        warn!(target = "net::witness", peer = %addr, error = %err, "witness stateless verification failed");
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Forged);
        return Err(NetError::Protocol(format!(
            "witness stateless verification failed: {err}"
        )));
    }

    warn!(
        peer = %addr,
        block_hash = %hex::encode(block_hash),
        "witness wire fetch verified statelessly"
    );
    Ok(witness)
}

/// S4-res-P03: fetch a version-2 witness and verify a (possibly contract)
/// block on the reconstructed partial state. The VM runtime is injected by
/// the caller through the core [`VmExecutor`] trait, so `strangecoin-net`
/// remains runtime-free. Capability/version mismatches stay honest typed
/// errors without a `WitnessViolation`; malformed or forged v2 bodies score
/// exactly like v1 failures.
#[allow(clippy::too_many_arguments)]
pub async fn fetch_witness_v2<V: VmExecutor>(
    addr: SocketAddr,
    network_id: u32,
    chain_id: u32,
    identity: &NodeKeypair,
    block_hash: [u8; 32],
    block: &Block,
    parent_state_root: &[u8; 32],
    rate_limiter: &RateLimiter,
    peer_manager: &PeerManager,
    peer_id: NodeId,
    shutdown: &Arc<AtomicBool>,
    vm: &mut V,
) -> Result<StateWitnessV2, NetError> {
    let mut stream = timeout(SYNC_CONNECT_TIMEOUT, TcpStream::connect(addr))
        .await
        .map_err(|_| NetError::Transport("witness v2 connect timed out".to_string()))??;
    let mut handshake =
        NoiseHandshake::initiator(&identity.noise_static_private_key(), identity, None)?;
    timeout(
        SYNC_IO_TIMEOUT,
        drive_initiator_handshake(&mut handshake, &mut stream),
    )
    .await
    .map_err(|_| NetError::Transport("witness v2 handshake timed out".to_string()))??;
    let (mut transport, _peer_node_id) = handshake.into_transport()?;

    let hello = Hello::new(
        network_id,
        Capability::Noise.bit() | Capability::Witness.bit() | Capability::WitnessV2.bit(),
        0,
    );
    send_frame(&mut transport, &mut stream, &hello.encode()).await?;
    let peer_hello = read_hello_frame(&mut transport, &mut stream, network_id).await?;
    if peer_hello.capabilities & Capability::WitnessV2.bit() == 0 {
        return Err(NetError::Peer(
            "peer does not advertise WITNESS_V2 capability".to_string(),
        ));
    }

    if shutdown.load(Ordering::Relaxed) {
        return Err(NetError::Peer(
            "shutdown during witness v2 fetch".to_string(),
        ));
    }
    match rate_limiter.check_rate(addr, MessageType::GetWitness) {
        Ok(()) => {}
        Err(RateLimitError::Exceeded) | Err(RateLimitError::Ban) => {
            return Err(NetError::RateLimit(
                "witness request bucket exhausted".to_string(),
            ));
        }
    }
    send_frame(
        &mut transport,
        &mut stream,
        &encode_get_witness_v2(&crate::protocol::witness::WitnessRequest {
            network_id,
            block_hash,
        }),
    )
    .await?;

    match rate_limiter.check_rate(addr, MessageType::Witness) {
        Ok(()) => {}
        Err(RateLimitError::Exceeded) | Err(RateLimitError::Ban) => {
            return Err(NetError::RateLimit(
                "witness response bucket exhausted".to_string(),
            ));
        }
    }
    let payload = timeout(SYNC_IO_TIMEOUT, recv_frame(&mut stream, &mut transport))
        .await
        .map_err(|_| NetError::Transport("witness v2 response timed out".to_string()))??;
    if payload.first() != Some(&MSG_WITNESS_V2) {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Missing);
        return Err(NetError::Protocol("expected WITNESS_V2 frame".to_string()));
    }
    let message: WitnessMsg = parse_witness(&payload).inspect_err(|_| {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Malformed);
    })?;
    let witness = check_witness_frame_v2(&message, network_id, &block_hash).inspect_err(|_| {
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Malformed);
    })?;
    if let Err(err) =
        verify_block_stateless_with_vm(parent_state_root, block, chain_id, &witness, vm)
    {
        warn!(target = "net::witness", peer = %addr, error = %err, "witness v2 stateless verification failed");
        peer_manager.record_witness_violation(peer_id, WitnessViolation::Forged);
        return Err(NetError::Protocol(format!(
            "witness v2 stateless verification failed: {err}"
        )));
    }

    warn!(
        peer = %addr,
        block_hash = %hex::encode(block_hash),
        "witness v2 wire fetch verified statelessly"
    );
    Ok(witness)
}
