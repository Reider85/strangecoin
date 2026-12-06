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

impl AcpClient {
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
