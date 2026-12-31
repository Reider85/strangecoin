//! S2-P19 — the async connection read loop: one task per live peer session.
//!
//! The loop claims the parked socket read half of a registered
//! [`Connection`] ([`Connection::take_read_half`]), then for every inbound
//! wire frame:
//!
//! 1. decrypt it through the session's Noise transport (`decrypt_frame`,
//!    length-checked before allocation — invariant #16);
//! 2. charge the ADR-0023 rate limiter (per-message-type sub-buckets where
//!    they exist, legacy sync classes for `GET_HEADERS`/`GET_BLOCKS`, the
//!    main bucket otherwise) and apply verdicts through
//!    [`PeerManager::apply_rate_verdict`] (S2-P16 production wiring);
//! 3. dispatch:
//!    * `GET_HEADERS` / `GET_BLOCKS` — served from read-only
//!      [`BlockchainView`] calls (the S2-P18 sync contract);
//!    * gossip `INV`/`GET_DATA`/`TX`/`BLOCKS`/`NOTFOUND`
//!      (`handle_inv` / `handle_get_data`, ADR-0010: inbound data is
//!      *enqueued* into the [`Inbox`], never applied here);
//!    * compact blocks `COMPACT_BLOCK`/`GET_BLOCK_TXN`/`BLOCK_TXN` (S2-P14
//!      live wiring; the announce-side gate on `Capability::CompactBlocks`
//!      lives in the node's announcer);
//!    * Erlay `ERLAY_RECONCILE` sketches (S2-P15 live wiring, gated on
//!      `Capability::Erlay`);
//!    * ACP `ACP_NEGOTIATE`/`ACP_TASK`/`ACP_SETTLE`/`ACP_REVOKE`
//!      (`0x0E..=0x11`, AI-P03 `acp` feature) — handler-validated, scored,
//!      never session-fatal;
//!    * unknown future tags — log + ignore (S2-P18 forward-compat, never a
//!      crash and never a ban).
//!
//! Clean exit: the loop breaks on shutdown flag, socket EOF, read timeout
//! ([`IDLE_READ_TIMEOUT`] — long-lived gossip sessions must outlive the
//! 10 s sync-exchange budget) or a rate-limit `Ban` verdict; on exit the
//! session is unregistered and the per-peer gossip/reconciliation state is
//! dropped.
//!
//! **Determinism** (Stage 2 checklist): the loop reads no clock except
//! timeout budgets (parameters) and the injected `Instant` edge of
//! `reconcile_at`/`due_at`; it uses no RNG (handshake keys come from the
//! SeedResolver); per-peer state maps are only point-accessed, never
//! iterated for output. Inbound dispatch order is wire order — arrival
//! order, not wall-clock order.

use super::manager::PeerManager;
use super::pool::Connection;
use crate::blockchain_view::BlockchainView;
use crate::error::NetError;
use crate::gossip::compact_blocks::{
    apply_block_txn, fill_up, handle_get_block_txn, CompactBlock, FillOutcome, GetBlockTxn,
};
use crate::gossip::erlay::fallback::fallback_full_relay;
use crate::gossip::erlay::reconcile::ReconciliationState;
use crate::gossip::erlay::ErlayReconcile;
use crate::gossip::inv::{Inv, InventoryItem, MAX_INV_BATCH};
use crate::gossip::{handle_get_data, handle_inv, GossipMessage, GossipState};
use crate::noise::NodeId;
use crate::protocol::hello::Capability;
use crate::protocol::{
    decode_message, decrypt_frame, encode_blocks, encode_headers, read_length_prefixed_async,
    InboundMessage, MAX_BLOCKS_BATCH, MAX_HEADERS_BATCH, MSG_GET_BLOCKS, MSG_GET_HEADERS,
};
use crate::rate_limiter::{MessageClass, MessageType, RateLimitError, RateLimiter};
use crate::sync_engine::{Inbox, Incoming};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::tcp::OwnedReadHalf;
use tokio::time::{interval, timeout, MissedTickBehavior};
use tracing::{debug, info, warn};

/// Budget for one idle read on a live session: long enough that a quiet
/// gossip peer is not dropped every few seconds, short enough that a dead
/// socket is noticed promptly.
pub const IDLE_READ_TIMEOUT: Duration = Duration::from_secs(300);
/// Poll cadence of the Erlay round trigger inside the loop.
const RECONCILE_POLL: Duration = Duration::from_secs(5);
/// Shutdown-flag observation cadence.
const SHUTDOWN_POLL: Duration = Duration::from_millis(100);
/// Read budget for the first frame after registration (handshake already
/// proved liveness; this only bounds a peer that connects and goes silent).
const FIRST_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Everything the connection loop needs from the node, bundled once per
/// session (all `Arc`s — cheap to clone into the spawned task).
pub struct ConnectionContext {
    pub peer_manager: Arc<PeerManager>,
    pub blockchain: Arc<dyn BlockchainView>,
    pub inbox: Inbox,
    pub gossip: Arc<Mutex<GossipState>>,
    pub rate_limiter: Arc<RateLimiter>,
    pub reconciliation: Arc<Mutex<ReconciliationState>>,
    pub shutdown: Arc<AtomicBool>,
    /// ACP handler (AI-P03) for tags `0x0E..=0x11`; `None` = frames are
    /// dropped with a debug log (handler not wired — e.g. test harnesses).
    /// Field exists only under the `acp` feature (struct-literal call sites
    /// carry a matching `#[cfg]`).
    #[cfg(feature = "acp")]
    pub acp: Option<Arc<crate::acp::AcpHandler>>,
    #[cfg(feature = "snapshot")]
    pub snapshot_source: Option<Arc<dyn crate::snapshot::SnapshotSource>>,
    /// Canonical v1 witness source (S4-res-P02). `None` = the node cannot
    /// serve witnesses; a request is ignored, never answered with a fake.
    #[cfg(feature = "witness")]
    pub witness_source: Option<Arc<dyn crate::witness::WitnessSource>>,
}

/// Drive one registered connection until shutdown, EOF, timeout or ban.
///
/// Claims the parked read half; a connection whose half was already claimed
/// (or never parked) returns immediately — one loop per session, never two
/// readers on one Noise transport (nonces must be consumed in order).
pub async fn run_connection(conn: Arc<Connection>, ctx: ConnectionContext) {
    let node_id = conn.node_id();
    let peer_addr = conn.peer_addr();
    let capabilities = conn.capabilities();
    let Some(mut read) = conn.take_read_half() else {
        warn!(
            target = "net::conn",
            peer = %node_id,
            "connection has no read half (already claimed?) — loop not started"
        );
        return;
    };
    info!(
        target = "net::conn",
        peer = %node_id,
        addr = %peer_addr,
        capabilities,
        "connection loop started"
    );

    // Compact blocks: keep the last compact message per hash so an arriving
    // BLOCK_TXN can complete it (bounded — only in-flight blocks).
    let mut pending_compact: HashMap<[u8; 32], (CompactBlock, GetBlockTxn)> = HashMap::new();
    let mut first_frame = true;

    let mut shutdown_tick = interval(SHUTDOWN_POLL);
    shutdown_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut reconcile_tick = interval(RECONCILE_POLL);
    reconcile_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        if ctx.shutdown.load(Ordering::Relaxed) {
            break;
        }
        let read_budget = if first_frame {
            FIRST_READ_TIMEOUT
        } else {
            IDLE_READ_TIMEOUT
        };
        tokio::select! {
            biased;
            _ = shutdown_tick.tick() => {}
            frame = read_encrypted_frame(&mut read, &conn, read_budget) => {
                first_frame = false;
                let raw = match frame {
                    Ok(raw) => raw,
                    Err(err) => {
                        debug!(
                            target: "net::conn",
                            peer = %node_id,
                            error = %err,
                            "connection read ended"
                        );
                        break;
                    }
                };
                if !dispatch_frame(&ctx, &conn, &raw, &mut pending_compact) {
                    break;
                }
            }
            _ = reconcile_tick.tick() => {
                maybe_start_reconciliation(&ctx, &conn, &mut reconcile_tick);
            }
        }
    }

    ctx.peer_manager.disconnect_peer(&node_id);
    ctx.gossip
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .forget_peer(&node_id);
    ctx.reconciliation
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .forget_peer(&node_id);
    info!(target = "net::conn", peer = %node_id, "connection loop stopped");
}

/// Read one length-prefixed frame and decrypt it. The async reader strips
/// the 4-byte length prefix; `decrypt_frame` wants it back (same trick as
/// the manager's HELLO reader).
async fn read_encrypted_frame(
    read: &mut OwnedReadHalf,
    conn: &Connection,
    budget: Duration,
) -> Result<Vec<u8>, NetError> {
    let body = timeout(budget, read_length_prefixed_async(read))
        .await
        .map_err(|_| NetError::Transport("connection read timeout".to_string()))??;
    let mut raw = Vec::with_capacity(4 + body.len());
    raw.extend_from_slice(&(body.len() as u32).to_be_bytes());
    raw.extend_from_slice(&body);
    let mut transport = conn.transport_mutex();
    decrypt_frame(&mut transport, &raw)
}

/// Handle one decrypted inbound payload. Returns `false` when the loop must
/// close the session.
fn dispatch_frame(
    ctx: &ConnectionContext,
    conn: &Connection,
    payload: &[u8],
    pending_compact: &mut HashMap<[u8; 32], (CompactBlock, GetBlockTxn)>,
) -> bool {
    let node_id = conn.node_id();
    let peer_addr = conn.peer_addr();
    let tag = payload.first().copied();

    // ADR-0023 (S2-P16 production wiring): charge the limiter before any
    // parsing. Sync classes ride their legacy sub-buckets; gossip types
    // their dedicated ones; everything else the main bucket.
    let verdict = match tag {
        Some(MSG_GET_HEADERS) => ctx
            .rate_limiter
            .check_class(peer_addr, MessageClass::GetHeaders),
        Some(MSG_GET_BLOCKS) => ctx
            .rate_limiter
            .check_class(peer_addr, MessageClass::GetBlocks),
        Some(t) => match message_type(t) {
            Some(msg_type) => ctx.rate_limiter.check_rate(peer_addr, msg_type),
            None => ctx.rate_limiter.check(peer_addr),
        },
        None => ctx.rate_limiter.check(peer_addr),
    };
    match verdict {
        Ok(()) => {}
        Err(RateLimitError::Exceeded) => {
            warn!(
                target: "net::conn",
                peer = %node_id,
                ?tag,
                "rate limit exceeded — message dropped"
            );
            ctx.peer_manager.apply_rate_verdict(
                node_id,
                &verdict,
                ctx.rate_limiter.config().ban_duration,
            );
            return true;
        }
        Err(RateLimitError::Ban) => {
            warn!(
                target = "net::conn",
                peer = %node_id,
                ?tag,
                "rate limit ban — closing connection"
            );
            ctx.peer_manager.apply_rate_verdict(
                node_id,
                &verdict,
                ctx.rate_limiter.config().ban_duration,
            );
            return false;
        }
    }

    match decode_message(payload) {
        Ok(InboundMessage::GetHeaders(from_height)) => {
            let headers = ctx
                .blockchain
                .headers_from_height(from_height, MAX_HEADERS_BATCH);
            match encode_headers(&headers) {
                Ok(out) => send_or_log(ctx, node_id, &out),
                Err(err) => {
                    warn!(target = "net::conn", peer = %node_id, error = %err, "headers encode failed");
                }
            }
            true
        }
        Ok(InboundMessage::GetBlocks(hashes)) => {
            let blocks = ctx.blockchain.blocks_by_hashes(&hashes, MAX_BLOCKS_BATCH);
            match encode_blocks(&blocks) {
                Ok(out) => send_or_log(ctx, node_id, &out),
                Err(err) => {
                    warn!(target = "net::conn", peer = %node_id, error = %err, "blocks encode failed");
                }
            }
            true
        }
        #[cfg(feature = "snapshot")]
        Ok(InboundMessage::GetSnapshot(request)) => serve_snapshot_request(ctx, conn, request),
        #[cfg(feature = "witness")]
        Ok(InboundMessage::GetWitness(request)) => serve_witness_request(ctx, conn, request),
        #[cfg(feature = "witness")]
        Ok(InboundMessage::GetWitnessV2(request)) => serve_witness_request_v2(ctx, conn, request),
        Ok(InboundMessage::KnownTag(tag)) => {
            // S5-core-P04 (ADR-0040 §5): sealed-envelope relay tag 0x19.
            #[cfg(feature = "encrypted")]
            if tag == crate::protocol::encrypted::MSG_SEALED_TX {
                return dispatch_sealed_tx(ctx, node_id, payload);
            }
            // Third-peer ACP relay (S5-acp-P01, ADR-0034): the inner signed
            // envelope is validated at every hop; only the final hop hands it
            // to the full handler (nonce + escrow + settlement).
            #[cfg(feature = "acp")]
            if tag == crate::protocol::acp_relay::MSG_ACP_RELAY {
                return dispatch_acp_relay(ctx, node_id, payload);
            }
            // ACP (AI-P03): app-layer messages between agents — the handler
            // owns validation + peer scoring; the session never closes on an
            // ACP refusal (the ADR-0022 ladder lives in scoring).
            #[cfg(feature = "acp")]
            if crate::protocol::acp::AcpKind::from_tag(tag).is_some() {
                return dispatch_acp(ctx, node_id, payload);
            }
            #[cfg(not(feature = "acp"))]
            let _ = tag;
            dispatch_gossip(ctx, conn, payload, pending_compact)
        }
        Ok(InboundMessage::UnknownMessage(bytes)) => {
            debug!(
                target = "net::conn",
                peer = %node_id,
                len = bytes.len(),
                tag = ?bytes.first(),
                "unknown message type — ignored (forward-compat, S2-P18)"
            );
            true
        }
        Err(err) => {
            warn!(
                target = "net::conn",
                peer = %node_id,
                error = %err,
                "malformed known request — protocol violation (closing)"
            );
            ctx.peer_manager.record_protocol_violation(node_id);
            false
        }
    }
}

/// ACP dispatch (AI-P03, ADR-0030): the rate-limit charge already happened
/// in [`dispatch_frame`] through the ACP sub-buckets (spec §7, V-44); here
/// the handler validates the envelope, nonce and escrow and scores the peer
/// itself. Every refusal keeps the session alive — bans happen through the
/// ADR-0022 scoring ladder, never by dropping the connection mid-message.
#[cfg(feature = "acp")]
fn dispatch_acp(ctx: &ConnectionContext, node_id: NodeId, payload: &[u8]) -> bool {
    let Some(handler) = ctx.acp.as_ref() else {
        debug!(
            target = "net::acp",
            peer = %node_id,
            "acp frame dropped — handler not wired on this node"
        );
        return true;
    };
    match handler.handle(payload, node_id) {
        Ok(accepted) => {
            debug!(
                target = "net::acp",
                peer = %node_id,
                kind = accepted.kind.as_str(),
                escrow_id = ?accepted.escrow_id,
                "acp message accepted"
            );
        }
        Err(err) => {
            warn!(
                target = "net::acp",
                peer = %node_id,
                error = %err,
                "acp message rejected"
            );
        }
    }
    true
}

/// Third-peer ACP relay dispatch (S5-acp-P01, ADR-0034, BF-S5-012 / Amendment A, V-65).
///
/// The source signature is verified at every hop with `validate_relay_frame`
/// (no nonce/escrow/settlement on relays). `hop_limit == 0` marks the final
/// hop — that node alone runs the full `AcpHandler::handle` pipeline; it needs
/// only `Capability::AcpRelayRecipient` (default on), not forwarding mode.
/// Earlier hops require `Capability::AcpRelay` (opt-in forwarding) and forward
/// to negotiated peers: final-hop frames to `AcpRelay | AcpRelayRecipient`
/// peers, intermediate hops to `AcpRelay` peers only, skipping the origin and
/// every peer already in the path. Paths are transparent and bounded; loops,
/// forged signatures and hop abuse feed the ADR-0022 ladder through the
/// relay-specific violation class.
#[cfg(feature = "acp")]
fn dispatch_acp_relay(ctx: &ConnectionContext, origin: NodeId, payload: &[u8]) -> bool {
    use crate::peer::scoring::AcpRelayViolation;
    use crate::protocol::acp_relay::{decode_relay, encode_relay, RelayDecodeError};
    use crate::protocol::hello::Capability;

    let Some(handler) = ctx.acp.as_ref() else {
        debug!(target = "net::acp", peer = %origin, "acp relay dropped — handler not wired");
        return true;
    };
    let local_caps = ctx.peer_manager.local_capabilities();
    let can_forward = local_caps & Capability::AcpRelay.bit() != 0;
    // A forwarder is also a recipient; a default node only needs the
    // recipient bit to accept final-hop frames addressed to its agents.
    let can_receive = can_forward || local_caps & Capability::AcpRelayRecipient.bit() != 0;
    if !can_receive {
        debug!(target = "net::acp", peer = %origin, "acp relay dropped — recipient capability disabled");
        return true;
    }

    let frame = match decode_relay(payload) {
        Ok(frame) => frame,
        Err(RelayDecodeError::LoopInPath) => {
            ctx.peer_manager
                .record_acp_relay_violation(origin, AcpRelayViolation::LoopInPath);
            return true;
        }
        Err(err) => {
            warn!(target = "net::acp", peer = %origin, error = %err, "malformed acp relay frame");
            ctx.peer_manager.record_protocol_violation(origin);
            return true;
        }
    };

    if frame.hop_limit > crate::protocol::acp_relay::MAX_ACP_RELAY_PATH as u8
        || (frame.path.len() >= crate::protocol::acp_relay::MAX_ACP_RELAY_PATH
            && frame.hop_limit > 0)
    {
        ctx.peer_manager
            .record_acp_relay_violation(origin, AcpRelayViolation::HopExceed);
        return true;
    }
    if frame.path.contains(&origin) {
        ctx.peer_manager
            .record_acp_relay_violation(origin, AcpRelayViolation::LoopInPath);
        return true;
    }
    match handler.validate_relay_frame(&frame.inner_frame) {
        Ok(()) => {}
        Err(crate::acp::AcpReject::BadSignature(err)) => {
            warn!(target = "net::acp", peer = %origin, error = %err, "forged relay source signature");
            ctx.peer_manager
                .record_acp_relay_violation(origin, AcpRelayViolation::ForgedSourceSig);
            return true;
        }
        Err(err) => {
            warn!(target = "net::acp", peer = %origin, error = %err, "invalid relayed acp envelope");
            ctx.peer_manager.record_protocol_violation(origin);
            return true;
        }
    }

    // Bounded dedup: the same signed frame arriving over two paths is handled
    // once per node. Keyed by the full frame digest (deterministic, no clock).
    let digest = *blake3::hash(payload).as_bytes();
    if !handler.mark_relay_seen(digest) {
        debug!(target = "net::acp", peer = %origin, "duplicate acp relay frame — deduped");
        return true;
    }

    if frame.hop_limit == 0 {
        match handler.handle(&frame.inner_frame, origin) {
            Ok(accepted) => {
                debug!(target = "net::acp", peer = %origin, kind = accepted.kind.as_str(), "relayed acp accepted at final hop");
            }
            Err(err) => {
                warn!(target = "net::acp", peer = %origin, error = %err, "relayed acp rejected at final hop");
            }
        }
        return true;
    }

    if !can_forward {
        debug!(target = "net::acp", peer = %origin, "acp relay dropped — forwarding capability disabled");
        return true;
    }

    let mut next_path = frame.path.clone();
    next_path.push(origin);
    let next_hop = frame.hop_limit - 1;
    let forwarded = match encode_relay(&frame.inner_frame, &next_path, next_hop) {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!(target = "net::acp", peer = %origin, error = %err, "relay re-encode failed");
            return true;
        }
    };
    // BF-S5-012 / ADR-0034 Amendment A: a final-hop frame needs only a
    // recipient-capable peer, while intermediate hops need a forwarder.
    let peer_mask = if next_hop == 0 {
        Capability::AcpRelay.bit() | Capability::AcpRelayRecipient.bit()
    } else {
        Capability::AcpRelay.bit()
    };
    for peer in ctx.peer_manager.connected_peers() {
        if peer == origin || next_path.contains(&peer) {
            continue;
        }
        let capable = ctx
            .peer_manager
            .peer_capabilities(&peer)
            .is_some_and(|caps| caps & peer_mask != 0);
        if capable {
            if let Err(err) = ctx.peer_manager.send_to_peer(&peer, &forwarded) {
                debug!(target = "net::acp", peer = %peer, error = %err, "acp relay send failed");
            }
        }
    }
    true
}

/// Sealed-envelope relay dispatch (S5-core-P04, ADR-0040 §5): malformed
/// envelopes fail closed and feed peer scoring; a newly pooled carrier is
/// relayed once to other connected peers that negotiated the
/// `EncryptedMempool` capability bit (dedup in the pool prevents loops).
#[cfg(feature = "encrypted")]
fn dispatch_sealed_tx(ctx: &ConnectionContext, node_id: NodeId, payload: &[u8]) -> bool {
    let sealed = match crate::protocol::encrypted::parse_sealed_tx(payload) {
        Ok(sealed) => sealed,
        Err(err) => {
            warn!(
                target = "net::encrypted",
                peer = %node_id,
                error = %err,
                "malformed SEALED_TX — protocol violation"
            );
            ctx.peer_manager.record_protocol_violation(node_id);
            return true;
        }
    };
    if !ctx.blockchain.insert_sealed_tx(sealed.clone()) {
        return true;
    }
    let frame = match crate::protocol::encrypted::encode_sealed_tx(&sealed) {
        Ok(frame) => frame,
        Err(err) => {
            warn!(target = "net::encrypted", error = %err, "sealed relay re-encode failed");
            return true;
        }
    };
    let bit = crate::protocol::hello::Capability::EncryptedMempool.bit();
    for peer in ctx.peer_manager.connected_peers() {
        if peer == node_id {
            continue;
        }
        let capable = ctx
            .peer_manager
            .peer_capabilities(&peer)
            .is_some_and(|caps| caps & bit != 0);
        if capable {
            if let Err(err) = ctx.peer_manager.send_to_peer(&peer, &frame) {
                debug!(
                    target = "net::encrypted",
                    peer = %peer,
                    error = %err,
                    "sealed relay send failed"
                );
            }
        }
    }
    true
}

/// Gossip-layer dispatch for every known non-sync tag.
fn dispatch_gossip(
    ctx: &ConnectionContext,
    conn: &Connection,
    payload: &[u8],
    pending_compact: &mut HashMap<[u8; 32], (CompactBlock, GetBlockTxn)>,
) -> bool {
    let node_id = conn.node_id();
    let peer_addr = conn.peer_addr();
    let message = match GossipMessage::parse(payload) {
        Ok(message) => message,
        Err(err) => {
            warn!(
                target = "net::conn",
                peer = %node_id,
                error = %err,
                "malformed gossip message — protocol violation"
            );
            ctx.peer_manager.record_protocol_violation(node_id);
            return true;
        }
    };

    match message {
        GossipMessage::Inv(inv) => {
            let responses = {
                let mut gossip = ctx.gossip.lock().unwrap_or_else(|p| p.into_inner());
                handle_inv(&inv, node_id, &mut gossip, ctx.blockchain.as_ref())
            };
            match responses {
                Ok(messages) => send_gossip_messages(ctx, node_id, &messages),
                Err(err) => {
                    warn!(target = "net::conn", peer = %node_id, error = %err, "INV handling failed");
                }
            }
        }
        GossipMessage::GetData(get_data) => {
            let responses = {
                let mut gossip = ctx.gossip.lock().unwrap_or_else(|p| p.into_inner());
                handle_get_data(&get_data, node_id, &mut gossip, ctx.blockchain.as_ref())
            };
            send_gossip_messages(ctx, node_id, &responses);
        }
        GossipMessage::Tx(tx) => {
            let txid = strangecoin_core::serialize::txid(&tx);
            let queued = ctx.inbox.push_inbound(Incoming::NewTx {
                tx,
                from: Some(peer_addr),
            });
            if queued {
                ctx.reconciliation
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .note_new_tx(txid);
            }
        }
        GossipMessage::Block(block) => {
            ctx.inbox.push_inbound(Incoming::NewBlock {
                block,
                from: Some(peer_addr),
            });
        }
        GossipMessage::NotFound(not_found) => {
            debug!(
                target = "net::conn",
                peer = %node_id,
                items = not_found.items.len(),
                "NOTFOUND received"
            );
        }
        GossipMessage::CompactBlock(compact) => match fill_up(&compact, ctx.blockchain.as_ref()) {
            Ok(FillOutcome::Complete(block)) => {
                ctx.inbox.push_inbound(Incoming::NewBlock {
                    block,
                    from: Some(peer_addr),
                });
            }
            Ok(FillOutcome::Missing(request)) => {
                match request.encode() {
                    Ok(out) => send_or_log(ctx, node_id, &out),
                    Err(err) => warn!(
                        target = "net::conn",
                        peer = %node_id,
                        error = %err,
                        "GET_BLOCK_TXN encode failed"
                    ),
                }
                let hash = strangecoin_core::serialize::header_hash(&compact.header);
                pending_compact.insert(hash, (compact, request));
            }
            Err(err) => {
                warn!(
                    target = "net::conn",
                    peer = %node_id,
                    error = %err,
                    "compact block fill-up failed — protocol violation"
                );
                ctx.peer_manager.record_protocol_violation(node_id);
            }
        },
        GossipMessage::GetBlockTxn(request) => {
            if let Some(response) = handle_get_block_txn(&request, ctx.blockchain.as_ref()) {
                match response.encode() {
                    Ok(out) => send_or_log(ctx, node_id, &out),
                    Err(err) => warn!(
                        target = "net::conn",
                        peer = %node_id,
                        error = %err,
                        "BLOCK_TXN encode failed"
                    ),
                }
            }
        }
        GossipMessage::BlockTxn(txn) => {
            if let Some((compact, request)) = pending_compact.remove(&txn.block_hash) {
                match apply_block_txn(
                    &compact,
                    &request.missing_indices,
                    &txn,
                    ctx.blockchain.as_ref(),
                ) {
                    Ok(block) => {
                        ctx.inbox.push_inbound(Incoming::NewBlock {
                            block,
                            from: Some(peer_addr),
                        });
                    }
                    Err(err) => {
                        warn!(
                            target = "net::conn",
                            peer = %node_id,
                            error = %err,
                            "BLOCK_TXN completion failed — protocol violation"
                        );
                        ctx.peer_manager.record_protocol_violation(node_id);
                    }
                }
            } else {
                debug!(
                    target = "net::conn",
                    peer = %node_id,
                    "BLOCK_TXN without a pending compact block — ignored"
                );
            }
        }
        GossipMessage::ErlayReconcile(reconcile) => {
            handle_erlay_reconcile(ctx, node_id, &reconcile);
        }
    }
    true
}

/// Handle an inbound reconciliation sketch: decode the difference, announce
/// our exclusive half as INV (or fall back to full relay), and answer with
/// our sketch when the peer asked for one.
fn handle_erlay_reconcile(ctx: &ConnectionContext, node_id: NodeId, message: &ErlayReconcile) {
    let now = Instant::now();
    let (outcome, reply_sketch) = {
        let mut reconciliation = ctx.reconciliation.lock().unwrap_or_else(|p| p.into_inner());
        let outcome = reconciliation.reconcile_at(&node_id, &message.sketch, now);
        let reply_sketch = if message.respond {
            // `reconcile_at` already built and stored the local sketch.
            reconciliation
                .peer(&node_id)
                .map(|record| record.last_sketch.clone())
        } else {
            None
        };
        (outcome, reply_sketch)
    };
    match outcome {
        Ok(txids) => {
            // Lock discipline: resolve `knows` under the gossip lock, then
            // release it before any send (pool lock is inner — never hold
            // an outer lock across it).
            let mut fresh_batches: Vec<Vec<InventoryItem>> = Vec::new();
            {
                let gossip = ctx.gossip.lock().unwrap_or_else(|p| p.into_inner());
                for chunk in txids.chunks(MAX_INV_BATCH) {
                    let fresh: Vec<InventoryItem> = chunk
                        .iter()
                        .copied()
                        .map(InventoryItem::tx)
                        .filter(|item| !gossip.knows(&node_id, item))
                        .collect();
                    if !fresh.is_empty() {
                        fresh_batches.push(fresh);
                    }
                }
            }
            for fresh in fresh_batches {
                match (Inv { items: fresh }).encode() {
                    Ok(out) => send_or_log(ctx, node_id, &out),
                    Err(err) => warn!(
                        target = "net::conn",
                        peer = %node_id,
                        error = %err,
                        "erlay INV encode failed"
                    ),
                }
            }
        }
        Err(err) => {
            warn!(
                target = "net::conn",
                peer = %node_id,
                error = %err,
                "erlay reconcile decode failed — full-relay fallback"
            );
            let mut gossip = ctx.gossip.lock().unwrap_or_else(|p| p.into_inner());
            fallback_full_relay(
                &[],
                &node_id,
                &ctx.peer_manager,
                &mut gossip,
                ctx.blockchain.as_ref(),
            );
        }
    }
    if let Some(sketch) = reply_sketch {
        match (ErlayReconcile {
            respond: false,
            sketch,
        })
        .encode()
        {
            Ok(out) => send_or_log(ctx, node_id, &out),
            Err(err) => warn!(
                target = "net::conn",
                peer = %node_id,
                error = %err,
                "erlay reply encode failed"
            ),
        }
    }
}

/// Periodically initiate a reconciliation round with an Erlay-capable peer
/// when the shared trigger says so (ADR-0021: interval **or** new-tx count).
fn maybe_start_reconciliation(
    ctx: &ConnectionContext,
    conn: &Connection,
    tick: &mut tokio::time::Interval,
) {
    let node_id = conn.node_id();
    if conn.capabilities() & Capability::Erlay.bit() == 0 {
        return;
    }
    let now = Instant::now();
    let sketch = {
        let mut reconciliation = ctx.reconciliation.lock().unwrap_or_else(|p| p.into_inner());
        if !reconciliation.due_at(now) {
            return;
        }
        let sketch = reconciliation.local_sketch(&node_id);
        // Stamp at send: the peer's answer resets the trigger again via
        // `reconcile_at`; without the stamp a silent peer would make the
        // loop re-send every poll tick.
        reconciliation.mark_reconciled_at(now);
        sketch
    };
    match (ErlayReconcile {
        respond: true,
        sketch,
    })
    .encode()
    {
        Ok(out) => send_or_log(ctx, node_id, &out),
        Err(err) => warn!(
            target = "net::conn",
            peer = %node_id,
            error = %err,
            "erlay sketch encode failed"
        ),
    }
    // Reset the poll interval so the next check is one full poll away.
    tick.reset();
}

fn send_gossip_messages(ctx: &ConnectionContext, node_id: NodeId, messages: &[GossipMessage]) {
    for message in messages {
        match message.encode() {
            Ok(out) => send_or_log(ctx, node_id, &out),
            Err(err) => warn!(
                target = "net::conn",
                peer = %node_id,
                error = %err,
                "gossip response encode failed"
            ),
        }
    }
}

#[cfg(feature = "snapshot")]
fn serve_snapshot_request(
    ctx: &ConnectionContext,
    conn: &Connection,
    request: crate::protocol::snapshot::SnapshotRequest,
) -> bool {
    use crate::protocol::snapshot::{
        chunk_total_len, encode_snapshot_chunk, encode_snapshot_header, SnapshotChunkMsg,
        SnapshotHeaderMsg, MAX_SNAPSHOT_CHUNKS, MAX_SNAPSHOT_CHUNK_PAYLOAD, MAX_SNAPSHOT_TOTAL,
        SNAPSHOT_HEADER_WIRE_LEN,
    };
    let node_id = conn.node_id();
    if conn.capabilities() & Capability::Snapshot.bit() == 0 {
        return true;
    }
    let Some(source) = ctx.snapshot_source.as_deref() else {
        return true;
    };
    let Some(bytes) = source.snapshot_bytes(request.network_id) else {
        return true;
    };
    if bytes.len() > MAX_SNAPSHOT_TOTAL || bytes.len() < SNAPSHOT_HEADER_WIRE_LEN + 32 {
        return true;
    }
    let chunk_count = chunk_total_len(bytes.len());
    if chunk_count == 0 || chunk_count > MAX_SNAPSHOT_CHUNKS {
        return true;
    }
    let header = encode_snapshot_header(&SnapshotHeaderMsg {
        network_id: request.network_id,
        total_len: bytes.len() as u64,
        chunk_count,
        header: bytes[..SNAPSHOT_HEADER_WIRE_LEN].to_vec(),
    });
    match header {
        Ok(out) => send_or_log(ctx, node_id, &out),
        Err(err) => {
            warn!(target = "net::conn", peer = %node_id, error = %err, "snapshot header encode failed");
            return true;
        }
    }
    for (index, part) in bytes.chunks(MAX_SNAPSHOT_CHUNK_PAYLOAD).enumerate() {
        match encode_snapshot_chunk(&SnapshotChunkMsg {
            network_id: request.network_id,
            index: index as u32,
            total: chunk_count,
            payload: part.to_vec(),
        }) {
            Ok(out) => send_or_log(ctx, node_id, &out),
            Err(err) => {
                warn!(target = "net::conn", peer = %node_id, error = %err, "snapshot chunk encode failed");
                break;
            }
        }
    }
    true
}

#[cfg(feature = "witness")]
fn serve_witness_request(
    ctx: &ConnectionContext,
    conn: &Connection,
    request: crate::protocol::witness::WitnessRequest,
) -> bool {
    use crate::protocol::witness::WitnessMsg;
    let node_id = conn.node_id();
    if conn.capabilities() & Capability::Witness.bit() == 0 {
        return true;
    }
    let Some(source) = ctx.witness_source.as_deref() else {
        return true;
    };
    let Some(bytes) = source.witness_bytes(&request.block_hash) else {
        return true;
    };
    let message = WitnessMsg {
        network_id: request.network_id,
        block_hash: request.block_hash,
        witness: bytes,
    };
    match crate::protocol::witness::encode_witness(&message) {
        Ok(out) => send_or_log(ctx, node_id, &out),
        Err(err) => {
            warn!(target = "net::witness", peer = %node_id, error = %err, "witness response encode failed");
        }
    }
    true
}

#[cfg(feature = "witness")]
fn serve_witness_request_v2(
    ctx: &ConnectionContext,
    conn: &Connection,
    request: crate::protocol::witness::WitnessRequest,
) -> bool {
    use crate::protocol::witness::WitnessMsg;
    let node_id = conn.node_id();
    if conn.capabilities() & Capability::WitnessV2.bit() == 0 {
        return true;
    }
    let Some(source) = ctx.witness_source.as_deref() else {
        return true;
    };
    let Some(bytes) = source.witness_v2_bytes(&request.block_hash) else {
        return true;
    };
    let message = WitnessMsg {
        network_id: request.network_id,
        block_hash: request.block_hash,
        witness: bytes,
    };
    match crate::protocol::witness::encode_witness_v2(&message) {
        Ok(out) => send_or_log(ctx, node_id, &out),
        Err(err) => {
            warn!(target = "net::witness", peer = %node_id, error = %err, "witness v2 response encode failed");
        }
    }
    true
}

fn send_or_log(ctx: &ConnectionContext, node_id: NodeId, payload: &[u8]) {
    if let Err(err) = ctx.peer_manager.send_to_peer(&node_id, payload) {
        debug!(
            target = "net::conn",
            peer = %node_id,
            error = %err,
            "response send failed (peer may have disconnected)"
        );
    }
}

/// Map a wire tag onto its ADR-0023 [`MessageType`] sub-bucket (types with
/// no dedicated bucket return `None` → main bucket only).
fn message_type(tag: u8) -> Option<MessageType> {
    use crate::discovery::addr_gossip::MSG_ADDR;
    use crate::gossip::compact_blocks::{MSG_BLOCK_TXN, MSG_COMPACT_BLOCK, MSG_GET_BLOCK_TXN};
    use crate::gossip::erlay::MSG_ERLAY_RECONCILE;
    use crate::gossip::get_data::MSG_GET_DATA;
    use crate::gossip::inv::{MSG_INV, MSG_TX};
    use crate::protocol::MSG_BLOCKS;
    match tag {
        MSG_INV => Some(MessageType::Inv),
        MSG_TX => Some(MessageType::Tx),
        MSG_BLOCKS => Some(MessageType::Block),
        MSG_GET_DATA => Some(MessageType::GetData),
        MSG_COMPACT_BLOCK => Some(MessageType::CompactBlock),
        MSG_GET_BLOCK_TXN => Some(MessageType::GetBlockTxn),
        MSG_BLOCK_TXN => Some(MessageType::BlockTxn),
        MSG_ERLAY_RECONCILE => Some(MessageType::ErlayReconcile),
        MSG_ADDR => Some(MessageType::Addr),
        #[cfg(feature = "acp")]
        crate::protocol::acp::MSG_ACP_NEGOTIATE => Some(MessageType::AcpNegotiate),
        #[cfg(feature = "acp")]
        crate::protocol::acp::MSG_ACP_TASK => Some(MessageType::AcpTask),
        #[cfg(feature = "acp")]
        crate::protocol::acp::MSG_ACP_SETTLE => Some(MessageType::AcpSettle),
        #[cfg(feature = "acp")]
        crate::protocol::acp::MSG_ACP_REVOKE => Some(MessageType::AcpRevoke),
        #[cfg(feature = "acp")]
        crate::protocol::acp_relay::MSG_ACP_RELAY => Some(MessageType::AcpRelay),
        #[cfg(feature = "snapshot")]
        crate::protocol::snapshot::MSG_GET_SNAPSHOT => Some(MessageType::GetSnapshot),
        #[cfg(feature = "snapshot")]
        crate::protocol::snapshot::MSG_SNAPSHOT_CHUNK => Some(MessageType::SnapshotChunk),
        #[cfg(feature = "witness")]
        crate::protocol::witness::MSG_GET_WITNESS => Some(MessageType::GetWitness),
        #[cfg(feature = "witness")]
        crate::protocol::witness::MSG_WITNESS => Some(MessageType::Witness),
        #[cfg(feature = "witness")]
        crate::protocol::witness::MSG_GET_WITNESS_V2 => Some(MessageType::GetWitness),
        #[cfg(feature = "witness")]
        crate::protocol::witness::MSG_WITNESS_V2 => Some(MessageType::Witness),
        #[cfg(feature = "encrypted")]
        crate::protocol::encrypted::MSG_SEALED_TX => Some(MessageType::SealedTx),
        _ => None,
    }
}
