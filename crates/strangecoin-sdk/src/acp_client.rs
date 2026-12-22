//! AI-P05 ACP client helpers (ADR-0030 wire, spec `docs/spec/acp_messages.md`).
//!
//! `AcpClient` signs, encodes and verifies the four ACP envelopes
//! (`0x0E..=0x11`) with the agent's own secp256k1 key. Delivery is an explicit
//! injected [`AcpWire`]: a Rust agent can hand the frame to its local Noise
//! connection, or relay the exact same bytes through its own node's
//! `agent_acpSend` RPC (AI-P09). Browser/Python agents use the relay path;
//! the node is trusted and applies the identical handler checks.
//!
//! Settlement is *not* faked: the client only produces signed messages that
//! reference an on-chain escrow txid. Executing `release`/`refund` belongs to
//! the node's `EscrowSettlement` (production: `RealEscrowVault` since AI-P08;
//! tests: an in-process chain-backed adapter).

use secp256k1::{Message, PublicKey, SecretKey};
use serde_json::{json, Value};

use strangecoin_net::protocol::acp::{signing_digest, AcpEnvelope};
use strangecoin_net::protocol::acp_relay::encode_relay;
use strangecoin_net::{AcpMessage, AcpNegotiate, AcpQuote, AcpRevoke, AcpSettle, AcpTask, AgentId};

use crate::acp_lifecycle::{
    ClientLifecycle, LifecycleError, LifecycleEvent, LifecycleRecord, TaskKey,
};
use crate::agent::AgentWallet;
use crate::error::{Result, SdkError};
use crate::rpc::RpcClient;

pub struct AcpClient {
    agent_id: AgentId,
    secret: SecretKey,
    lifecycle: ClientLifecycle,
}

impl AcpClient {
    pub fn new(secret: SecretKey) -> Result<Self> {
        let secp = secp256k1::Secp256k1::signing_only();
        let public = PublicKey::from_secret_key(&secp, &secret);
        Ok(Self {
            agent_id: AgentId(public.serialize()),
            secret,
            lifecycle: ClientLifecycle::default(),
        })
    }

    pub fn from_wallet(wallet: &AgentWallet) -> Result<Self> {
        Self::new(wallet.secret()?)
    }

    pub fn id(&self) -> AgentId {
        self.agent_id
    }

    pub fn hex_id(&self) -> String {
        self.agent_id.to_hex()
    }

    /// Deterministic ECDSA signature over `blake3(escrow_id_bytes)` — the
    /// digest the WASM EscrowVault checks for release/refund (RFC 6979, no
    /// RNG). Both parties sign the same bytes.
    pub fn sign_escrow_id(&self, id_bytes: &[u8; 8]) -> [u8; 64] {
        let digest = blake3::hash(id_bytes);
        let message = Message::from_digest(*digest.as_bytes());
        secp256k1::Secp256k1::signing_only()
            .sign_ecdsa(&message, &self.secret)
            .serialize_compact()
    }

    /// The exact digest an envelope signature covers — exposed so tests can
    /// cross-check the SDK and the node handler agree on the signing bytes.
    pub fn signing_digest(&self, message: &AcpMessage) -> Result<[u8; 32]> {
        signing_digest(message, &self.agent_id)
            .map_err(|err| SdkError::Acp(format!("signing digest: {err}")))
    }

    fn sign(&self, message: AcpMessage) -> Result<AcpEnvelope> {
        AcpEnvelope::sign(message, self.agent_id, &self.secret)
            .map_err(|err| SdkError::Acp(format!("envelope sign: {err}")))
    }

    pub fn negotiate(
        &self,
        counterparty: AgentId,
        nonce: u64,
        task_spec: Value,
        quote: Option<AcpQuote>,
    ) -> Result<AcpEnvelope> {
        self.sign(AcpMessage::Negotiate(AcpNegotiate {
            agent_id_a: self.agent_id,
            agent_id_b: counterparty,
            agent_nonce: nonce,
            task_spec,
            quote,
        }))
    }

    /// Quote response (B → A): the pair fields keep the original
    /// `(assigner, performer)` order (spec §3.1); only the signer changes.
    pub fn quote(
        &self,
        assigner: AgentId,
        performer: AgentId,
        nonce: u64,
        task_spec: Value,
        quote: AcpQuote,
    ) -> Result<AcpEnvelope> {
        self.sign(AcpMessage::Negotiate(AcpNegotiate {
            agent_id_a: assigner,
            agent_id_b: performer,
            agent_nonce: nonce,
            task_spec,
            quote: Some(quote),
        }))
    }

    pub fn task(
        &self,
        counterparty: AgentId,
        nonce: u64,
        task_spec: Value,
        escrow_txid: [u8; 32],
        deadline_block: u64,
    ) -> Result<AcpEnvelope> {
        self.sign(AcpMessage::Task(AcpTask {
            agent_id_a: self.agent_id,
            agent_id_b: counterparty,
            agent_nonce: nonce,
            task_spec,
            escrow_txid,
            deadline_block,
        }))
    }

    /// Agent A signs SETTLE: `signature_a` is produced here, `signature_b`
    /// comes from B's `sign_escrow_id` (mutual consent, §8.2).
    pub fn settle(
        &self,
        counterparty: AgentId,
        nonce: u64,
        escrow_txid: [u8; 32],
        escrow_id_bytes: &[u8; 8],
        signature_b: [u8; 64],
    ) -> Result<AcpEnvelope> {
        self.sign(AcpMessage::Settle(AcpSettle {
            agent_id_a: self.agent_id,
            agent_id_b: counterparty,
            agent_nonce: nonce,
            escrow_txid,
            settle_signature_a: self.sign_escrow_id(escrow_id_bytes),
            settle_signature_b: signature_b,
        }))
    }

    /// REVOKE: `signature_b = None` + `deadline_passed = true` is the
    /// unilateral timeout refund; both signatures + `false` is mutual cancel.
    pub fn revoke(
        &self,
        counterparty: AgentId,
        nonce: u64,
        escrow_txid: [u8; 32],
        escrow_id_bytes: &[u8; 8],
        signature_b: Option<[u8; 64]>,
        deadline_passed: bool,
    ) -> Result<AcpEnvelope> {
        self.sign(AcpMessage::Revoke(AcpRevoke {
            agent_id_a: self.agent_id,
            agent_id_b: counterparty,
            agent_nonce: nonce,
            escrow_txid,
            revoke_signature_a: self.sign_escrow_id(escrow_id_bytes),
            revoke_signature_b: signature_b,
            deadline_passed,
        }))
    }

    pub fn verify(envelope: &AcpEnvelope) -> Result<()> {
        envelope
            .verify()
            .map_err(|err| SdkError::Acp(format!("envelope verify: {err}")))
    }

    pub async fn relay_frame(rpc: &RpcClient, token: &str, frame: &[u8]) -> Result<Value> {
        rpc.call_with_bearer(
            "agent_acpSend",
            json!({ "frame": hex::encode(frame) }),
            Some(token),
        )
        .await
    }

    pub async fn relay_send(
        &self,
        rpc: &RpcClient,
        token: &str,
        envelope: &AcpEnvelope,
    ) -> Result<Value> {
        Self::relay_frame(rpc, token, &envelope.encode_wire()).await
    }

    pub fn lifecycle(&self) -> &ClientLifecycle {
        &self.lifecycle
    }

    pub fn apply_lifecycle(
        &mut self,
        key: TaskKey,
        event: LifecycleEvent,
    ) -> std::result::Result<LifecycleRecord, LifecycleError> {
        self.lifecycle.apply(key, event)
    }
}

/// A byte pipe for ACP frames (a Noise connection half, an in-memory test
/// pair, or a future relay). Kept as a trait so the SDK never claims to own a
/// transport it does not have.
pub trait AcpWire: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<()>;
    fn receive(&mut self) -> Result<Vec<u8>>;
}

/// One third-peer relay candidate (S5-acp-P01, ADR-0034). `peer` is an opaque
/// identifier supplied by discovery — the SDK never fabricates peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpRelayRoute {
    /// Opaque relay peer handle (e.g. a hex `NodeId` from a node RPC).
    pub peer: String,
    /// Relay hops this route may still forward (1..=3).
    pub hop_limit: u8,
}

/// Discovery of relay-capable peers. The v1 seam is injected: the SDK has no
/// P2P peer list, so an implementation must derive routes from a trusted node
/// surface or a test harness (never hardcode them).
pub trait AcpPeerDiscovery: Send {
    fn relay_routes(&self) -> Result<Vec<AcpRelayRoute>>;
}

/// Transport seam for relay frames: sends the canonical `0x1A` frame to one
/// discovered route (a Noise connection half or an in-memory test pair).
pub trait AcpRelaySink: Send {
    fn send_relay(&mut self, route: &AcpRelayRoute, frame: &[u8]) -> Result<()>;
}

/// Which honest path delivered a relayed envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayOutcome {
    /// At least one third-peer relay accepted the frame.
    Relayed { routes: usize },
    /// No relay peers were available; the trusted own-node bridge was used.
    OwnNode,
}

impl AcpClient {
    /// Send an already-signed envelope through third-peer relays, falling
    /// back to the trusted own-node `agent_acpSend` bridge when discovery
    /// returns no routes. Returns a typed `AcpRelayUnavailable` when neither
    /// path exists — never a fabricated success (ADR-0034 §8, honesty rule).
    pub async fn send_relayed(
        &self,
        discovery: &dyn AcpPeerDiscovery,
        sink: &mut dyn AcpRelaySink,
        rpc: Option<&RpcClient>,
        token: Option<&str>,
        envelope: &AcpEnvelope,
        hop_limit: u8,
    ) -> Result<RelayOutcome> {
        let routes = discovery.relay_routes()?;
        if !routes.is_empty() {
            let frame = encode_relay(&envelope.encode_wire(), &[], hop_limit)
                .map_err(|err| SdkError::Acp(format!("relay frame encode: {err}")))?;
            let mut delivered = 0usize;
            let mut last_error = None;
            for route in &routes {
                match sink.send_relay(route, &frame) {
                    Ok(()) => delivered += 1,
                    Err(err) => last_error = Some(err),
                }
            }
            if delivered > 0 {
                return Ok(RelayOutcome::Relayed { routes: delivered });
            }
            return Err(last_error.unwrap_or_else(|| {
                SdkError::AcpRelayUnavailable("all relay routes refused the frame".into())
            }));
        }
        match (rpc, token) {
            (Some(rpc), Some(token)) => {
                Self::relay_frame(rpc, token, &envelope.encode_wire()).await?;
                Ok(RelayOutcome::OwnNode)
            }
            _ => Err(SdkError::AcpRelayUnavailable(
                "no relay peers and no own-node bridge".into(),
            )),
        }
    }

    pub fn send(&self, wire: &mut dyn AcpWire, envelope: &AcpEnvelope) -> Result<()> {
        wire.send(&envelope.encode_wire())
    }

    pub fn receive(&self, wire: &mut dyn AcpWire) -> Result<AcpEnvelope> {
        let bytes = wire.receive()?;
        let envelope = AcpEnvelope::decode_wire(&bytes)
            .map_err(|err| SdkError::Acp(format!("wire decode: {err}")))?;
        Self::verify(&envelope)?;
        Ok(envelope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::VecDeque;

    struct MemoryWire {
        frames: VecDeque<Vec<u8>>,
    }

    impl AcpWire for MemoryWire {
        fn send(&mut self, bytes: &[u8]) -> Result<()> {
            self.frames.push_back(bytes.to_vec());
            Ok(())
        }

        fn receive(&mut self) -> Result<Vec<u8>> {
            self.frames
                .pop_front()
                .ok_or_else(|| SdkError::Acp("empty wire".into()))
        }
    }

    #[test]
    fn envelope_round_trip_is_signed_and_encoded() {
        let a = AcpClient::new(SecretKey::from_slice(&[3u8; 32]).unwrap()).unwrap();
        let b = AcpClient::new(SecretKey::from_slice(&[4u8; 32]).unwrap()).unwrap();
        let env = a
            .negotiate(
                b.id(),
                1,
                json!({"task": "read"}),
                Some(AcpQuote {
                    amount_sc: 50,
                    deadline_blocks: 100,
                    fee_quote: None,
                }),
            )
            .unwrap();
        AcpClient::verify(&env).unwrap();
        let mut wire = MemoryWire {
            frames: VecDeque::new(),
        };
        a.send(&mut wire, &env).unwrap();
        let decoded = b.receive(&mut wire).unwrap();
        assert_eq!(decoded, env);
    }

    struct FixedRoutes(Vec<AcpRelayRoute>);

    impl AcpPeerDiscovery for FixedRoutes {
        fn relay_routes(&self) -> Result<Vec<AcpRelayRoute>> {
            Ok(self.0.clone())
        }
    }

    struct CaptureSink(Vec<(String, Vec<u8>)>);

    impl AcpRelaySink for CaptureSink {
        fn send_relay(&mut self, route: &AcpRelayRoute, frame: &[u8]) -> Result<()> {
            self.0.push((route.peer.clone(), frame.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn relay_mode_preserves_source_signature_and_falls_back_honestly() {
        use strangecoin_net::protocol::acp_relay::{decode_relay, MSG_ACP_RELAY};

        let a = AcpClient::new(SecretKey::from_slice(&[9u8; 32]).unwrap()).unwrap();
        let envelope = a
            .negotiate(a.id(), 1, json!({"task": "relay"}), None)
            .unwrap();
        let routes = FixedRoutes(vec![
            AcpRelayRoute {
                peer: "relay-c".into(),
                hop_limit: 1,
            },
            AcpRelayRoute {
                peer: "relay-d".into(),
                hop_limit: 1,
            },
        ]);
        let mut sink = CaptureSink(Vec::new());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = rt
            .block_on(a.send_relayed(&routes, &mut sink, None, None, &envelope, 1))
            .unwrap();
        assert_eq!(outcome, RelayOutcome::Relayed { routes: 2 });
        assert_eq!(sink.0.len(), 2);
        for (peer, frame) in &sink.0 {
            assert!(peer.starts_with("relay-"));
            assert_eq!(frame[0], MSG_ACP_RELAY);
            let decoded = decode_relay(frame).unwrap();
            assert_eq!(decoded.inner_frame, envelope.encode_wire());
            assert!(decoded.path.is_empty());
            assert_eq!(decoded.hop_limit, 1);
        }
        AcpClient::verify(&envelope).unwrap();

        let no_routes = FixedRoutes(Vec::new());
        let err = rt.block_on(a.send_relayed(&no_routes, &mut sink, None, None, &envelope, 1));
        assert!(matches!(err, Err(SdkError::AcpRelayUnavailable(_))));
    }

    #[test]
    fn escrow_signatures_are_deterministic_and_relay_is_honest() {
        let a = AcpClient::new(SecretKey::from_slice(&[5u8; 32]).unwrap()).unwrap();
        assert_eq!(a.sign_escrow_id(&[7u8; 8]), a.sign_escrow_id(&[7u8; 8]));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let rpc = RpcClient::new(
            "127.0.0.1:1".parse().unwrap(),
            "127.0.0.1:1".parse().unwrap(),
        );
        let envelope = a.negotiate(a.id(), 0, json!({}), None).unwrap();
        let err = rt.block_on(a.relay_send(&rpc, "session-token", &envelope));
        assert!(matches!(err, Err(SdkError::Io(_))));
    }
}
