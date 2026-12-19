//! Error types for the agent API layer

use thiserror::Error;

use crate::backend::BackendError;

/// Result type for agent API operations
pub type AgentResult<T> = Result<T, AgentError>;

/// Error types for agent API operations
#[derive(Debug, Error)]
pub enum AgentError {
    /// Session not found or invalid
    #[error("Session not found: {0}")]
    SessionNotFound(String),

    /// Session expired
    #[error("Session expired: {0}")]
    SessionExpired(String),

    /// Invalid session token
    #[error("Invalid session token")]
    InvalidSessionToken,

    /// Authentication failed
    #[error("Authentication failed: {0}")]
    AuthenticationFailed(String),

    /// Permission denied
    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    /// Invalid request parameters
    #[error("Invalid parameters: {0}")]
    InvalidParameters(String),

    /// Transaction validation failed
    #[error("Transaction validation failed: {0}")]
    TransactionValidation(String),

    /// Batch processing failed
    #[error("Batch processing failed: {0}")]
    BatchProcessing(String),

    /// Blockchain operation failed
    #[error("Blockchain operation failed: {0}")]
    BlockchainOperation(String),

    /// Internal server error
    #[error("Internal server error: {0}")]
    InternalError(String),

    /// Rate limit exceeded
    #[error("Rate limit exceeded")]
    RateLimitExceeded,

    /// Method not found
    #[error("Method not found: {0}")]
    MethodNotFound(String),

    /// Session limit exceeded
    #[error("Session limit exceeded")]
    SessionLimitExceeded,

    /// Sponsorship not found
    #[error("Sponsorship not found: {0}")]
    SponsorshipNotFound(String),

    /// Invalid signature
    #[error("Invalid signature")]
    InvalidSignature,

    /// Agent not found
    #[error("Agent not found: {0}")]
    AgentNotFound(String),

    /// Sponsor quota exhausted for the current height window (ADR-0032 §4).
    #[error("sponsor quota exceeded: {0}")]
    QuotaExceeded(String),

    /// On-chain paymaster deposit cannot cover the sponsored operation.
    #[error("paymaster insolvent: {0}")]
    PaymasterInsolvent(String),

    /// Sponsor policy denied the operation (whitelist/method/gas scope).
    #[error("sponsor policy denied: {0}")]
    PolicyDenied(String),

    /// The node has no signing key for agents (`[rpc] agent_signer = "none"`).
    /// Fails closed before any transaction is built or submitted.
    #[error("agent signing unavailable: {0}")]
    SigningUnavailable(String),

    /// No `ActivityIndex` source is configured (`[indexer]` disabled).
    /// Never substituted with fabricated rows.
    #[error("agent activity indexer unavailable: {0}")]
    IndexerUnavailable(String),

    /// No local ACP handler was injected into the API layer (AI-P09).
    #[error("ACP relay unavailable: {0}")]
    AcpRelayUnavailable(String),

    /// The node's ACP handler rejected a relayed envelope (AI-P09).
    #[error("ACP envelope rejected: {0}")]
    AcpRejected(String),
}

impl AgentError {
    /// Convert to JSON-RPC error code
    pub fn json_rpc_code(&self) -> i32 {
        match self {
            AgentError::SessionNotFound(_) => -32001,
            AgentError::SessionExpired(_) => -32002,
            AgentError::InvalidSessionToken => -32003,
            AgentError::AuthenticationFailed(_) => -32004,
            AgentError::PermissionDenied(_) => -32005,
            AgentError::InvalidParameters(_) => -32006,
            AgentError::TransactionValidation(_) => -32007,
            AgentError::BatchProcessing(_) => -32008,
            AgentError::BlockchainOperation(_) => -32009,
            AgentError::InternalError(_) => -32010,
            AgentError::RateLimitExceeded => -32011,
            AgentError::MethodNotFound(_) => -32012,
            AgentError::SessionLimitExceeded => -32013,
            AgentError::SponsorshipNotFound(_) => -32014,
            AgentError::InvalidSignature => -32015,
            AgentError::AgentNotFound(_) => -32016,
            AgentError::QuotaExceeded(_) => -32020,
            AgentError::PaymasterInsolvent(_) => -32021,
            AgentError::PolicyDenied(_) => -32022,
            AgentError::SigningUnavailable(_) => -32040,
            AgentError::IndexerUnavailable(_) => -32017,
            AgentError::AcpRelayUnavailable(_) => -32018,
            AgentError::AcpRejected(_) => -32019,
        }
    }

    /// Create a session not found error
    pub fn session_not_found(session_id: &str) -> Self {
        AgentError::SessionNotFound(session_id.to_string())
    }

    /// Create a permission denied error
    pub fn permission_denied(method: &str) -> Self {
        AgentError::PermissionDenied(format!("Access to '{}' denied", method))
    }

    /// Create an invalid parameters error
    pub fn invalid_parameters(detail: &str) -> Self {
        AgentError::InvalidParameters(detail.to_string())
    }

    /// Create a blockchain operation error
    pub fn blockchain_operation(detail: &str) -> Self {
        AgentError::BlockchainOperation(detail.to_string())
    }
}

impl From<BackendError> for AgentError {
    fn from(err: BackendError) -> Self {
        match err {
            BackendError::NotFound(what) => AgentError::AgentNotFound(what),
            BackendError::Rejected(why) => AgentError::TransactionValidation(why),
            BackendError::Unsupported(what) => {
                AgentError::BlockchainOperation(format!("unsupported: {what}"))
            }
            BackendError::Internal(why) => AgentError::BlockchainOperation(why),
        }
    }
}

/// Typed error for the `eth_*`/`sc_*` JSON-RPC surface (S4-core-P01).
///
/// Codes follow JSON-RPC 2.0 (`-32600..-32603`) plus a documented
/// Strangecoin range (`-32040..-32051`). Honest stubs use explicit codes
/// instead of fabricating data (honesty rule, prompt-stage4.md §0).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RpcError {
    #[error("invalid params: {0}")]
    InvalidParams(String),
    #[error("method not found: {0}")]
    MethodNotFound(String),
    #[error("signing not supported by the node: {0}")]
    SigningNotSupported(String),
    #[error("invalid transaction: {0}")]
    InvalidTransaction(String),
    #[error("transaction rejected: {0}")]
    TransactionRejected(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("rate limit exceeded")]
    RateLimited,
    #[error("too many connections")]
    TooManyConnections,
    #[error("subscription error: {0}")]
    Subscription(String),
    #[error("agent session required for ACP relay: {0}")]
    AgentSessionRequired(String),
    #[error("ACP relay unavailable: {0}")]
    AcpRelayUnavailable(String),
    #[error("ACP envelope rejected: {0}")]
    AcpRejected(String),
    #[error("agent session permission denied: {0}")]
    AgentPermissionDenied(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl RpcError {
    /// JSON-RPC 2.0 error code for this variant.
    pub fn code(&self) -> i32 {
        match self {
            RpcError::InvalidParams(_) => -32602,
            RpcError::MethodNotFound(_) => -32601,
            RpcError::SigningNotSupported(_) => -32040,
            RpcError::InvalidTransaction(_) => -32041,
            RpcError::TransactionRejected(_) => -32042,
            RpcError::NotFound(_) => -32043,
            RpcError::Unsupported(_) => -32044,
            RpcError::RateLimited => -32045,
            RpcError::TooManyConnections => -32046,
            RpcError::Subscription(_) => -32047,
            RpcError::AgentSessionRequired(_) => -32048,
            RpcError::AcpRelayUnavailable(_) => -32049,
            RpcError::AcpRejected(_) => -32050,
            RpcError::AgentPermissionDenied(_) => -32051,
            RpcError::Internal(_) => -32603,
        }
    }
}

impl From<BackendError> for RpcError {
    fn from(err: BackendError) -> Self {
        match err {
            BackendError::NotFound(what) => RpcError::NotFound(what),
            BackendError::Rejected(why) => RpcError::TransactionRejected(why),
            BackendError::Unsupported(what) => RpcError::Unsupported(what),
            BackendError::Internal(why) => RpcError::Internal(why),
        }
    }
}

/// Result alias for RPC method handlers.
pub type RpcResult<T> = Result<T, RpcError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_json_rpc_codes() {
        assert_eq!(
            AgentError::session_not_found("test").json_rpc_code(),
            -32001
        );
        assert_eq!(
            AgentError::permission_denied("test").json_rpc_code(),
            -32005
        );
        assert_eq!(
            AgentError::invalid_parameters("test").json_rpc_code(),
            -32006
        );
    }
}
