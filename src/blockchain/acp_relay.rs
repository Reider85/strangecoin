//! Trusted local ACP relay adapter (AI-P09). The API crate stays free of
//! `strangecoin-net`; this node-side seam reuses the very same `AcpHandler`
//! instance as the P2P connection loops.

use std::sync::Arc;

use async_trait::async_trait;
use strangecoin_api::{
    AcpCaller, AcpRelay, AcpRelayError, AcpRelayOutcome, AcpSessionGate, AgentError, AgentResult,
    AgentSessionManager, SessionToken,
};
use strangecoin_net::{AcpEnvelope, AcpHandler, NodeId};

pub struct NodeAcpRelay {
    handler: Arc<AcpHandler>,
}

impl NodeAcpRelay {
    pub fn new(handler: Arc<AcpHandler>) -> Self {
        Self { handler }
    }
}

impl AcpRelay for NodeAcpRelay {
    fn relay(&self, frame: &[u8]) -> Result<AcpRelayOutcome, AcpRelayError> {
        if frame.len() > strangecoin_api::MAX_ACP_RELAY_BYTES {
            return Err(AcpRelayError::TooLarge(frame.len()));
        }
        let envelope = AcpEnvelope::decode_wire(frame)
            .map_err(|err| AcpRelayError::Malformed(err.to_string()))?;
        let mut seed = b"acp-relay-v1".to_vec();
        seed.extend_from_slice(&envelope.sender_agent_id.0);
        let peer = NodeId::from_public_bytes(*blake3::hash(&seed).as_bytes());
        let accepted = self
            .handler
            .handle(frame, peer)
            .map_err(|err| AcpRelayError::Rejected(err.to_string()))?;
        Ok(AcpRelayOutcome {
            kind: accepted.kind.as_str().to_string(),
            sender_agent_id: accepted.sender.to_hex(),
            escrow_txid: accepted.escrow_txid.map(hex::encode),
        })
    }
}

pub struct NodeAcpSessionGate {
    sessions: Arc<AgentSessionManager>,
}

impl NodeAcpSessionGate {
    pub fn new(sessions: Arc<AgentSessionManager>) -> Self {
        Self { sessions }
    }
}

#[async_trait]
impl AcpSessionGate for NodeAcpSessionGate {
    async fn authorize(&self, bearer: &str) -> AgentResult<AcpCaller> {
        let token: SessionToken =
            serde_json::from_str(bearer).map_err(|_| AgentError::InvalidSessionToken)?;
        if !token.verify_signature() {
            return Err(AgentError::InvalidSessionToken);
        }
        let session = self.sessions.validate_session_token(&token).await?;
        Ok(AcpCaller {
            session_id: session.session_id,
            agent_id: session.agent_id,
            permissions: session.permissions,
        })
    }
}
