//! ACP relay seam (AI-P09). The API crate never depends on `strangecoin-net`:
//! the node injects a byte-level adapter over its trusted local `AcpHandler`.

use crate::error::{AgentError, AgentResult};
use crate::session::SessionPermission;
use async_trait::async_trait;
use strangecoin_core::types::AgentId;

pub const MAX_ACP_RELAY_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpRelayOutcome {
    pub kind: String,
    pub sender_agent_id: String,
    pub escrow_txid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AcpRelayError {
    #[error("ACP relay unavailable: {0}")]
    Unavailable(String),
    #[error("ACP frame too large: {0} bytes")]
    TooLarge(usize),
    #[error("malformed ACP frame: {0}")]
    Malformed(String),
    #[error("ACP envelope rejected: {0}")]
    Rejected(String),
}

pub trait AcpRelay: Send + Sync {
    fn relay(&self, wire_frame: &[u8]) -> Result<AcpRelayOutcome, AcpRelayError>;
}

pub struct UnavailableRelay;

impl AcpRelay for UnavailableRelay {
    fn relay(&self, _wire_frame: &[u8]) -> Result<AcpRelayOutcome, AcpRelayError> {
        Err(AcpRelayError::Unavailable(
            "no local ACP handler configured".into(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AcpCaller {
    pub session_id: String,
    pub agent_id: AgentId,
    pub permissions: Vec<SessionPermission>,
}

#[async_trait]
pub trait AcpSessionGate: Send + Sync {
    async fn authorize(&self, bearer: &str) -> AgentResult<AcpCaller>;
}

pub fn relay_error(error: AcpRelayError) -> AgentError {
    match error {
        AcpRelayError::Unavailable(why) => AgentError::AcpRelayUnavailable(why),
        AcpRelayError::TooLarge(size) => AgentError::InvalidParameters(format!(
            "ACP frame exceeds {MAX_ACP_RELAY_BYTES} bytes: {size}"
        )),
        AcpRelayError::Malformed(why) => AgentError::InvalidParameters(why),
        AcpRelayError::Rejected(why) => AgentError::AcpRejected(why),
    }
}
