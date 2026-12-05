//! Write-tool authorization seam (AI-P07, ADR-0029 amendment 13).
//!
//! `strangecoin-mcp` cannot depend on `strangecoin-api` (that crate already
//! depends on MCP — a cycle), so the AI-P06 session infrastructure crosses
//! the strangler boundary as a neutral trait. Absence of an authorizer is
//! fail-closed: no write tool is reachable anonymously, on any transport.

use crate::McpError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPermission {
    SubmitTransaction,
}

pub trait SessionAuthorizer: Send + Sync {
    fn authorize(&self, token: &str, permission: SessionPermission) -> Result<(), McpError>;
}

pub struct NoSessionAuthorizer;

impl SessionAuthorizer for NoSessionAuthorizer {
    fn authorize(&self, _token: &str, _permission: SessionPermission) -> Result<(), McpError> {
        Err(McpError::Rejected(
            "write tool requires a session token and no session authorizer is configured".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_authorizer_is_fail_closed() {
        let err = NoSessionAuthorizer
            .authorize("anything", SessionPermission::SubmitTransaction)
            .unwrap_err();
        assert!(matches!(err, McpError::Rejected(_)));
    }
}
