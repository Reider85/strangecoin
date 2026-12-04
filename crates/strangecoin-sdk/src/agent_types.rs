//! Shared, canonical shapes of the agent SDK (AI-P05).
//!
//! These types are the single source of truth for the TypeScript bindings
//! generated through `ts-rs` (ADR-0028 Amendment B) and for the JSON shapes
//! consumed by the pure-Python SDK. Every field is deterministic: no wall
//! clock, no RNG, no floating point, sorted containers only.

use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// Stable string agent id (hashed to a hardened u31 HD index).
    pub agent_id: String,
    /// bech32 address of the agent's root key.
    pub address: String,
    /// Chain id the address was encoded for.
    pub chain_id: u32,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBalance {
    pub address: String,
    /// Confirmed balance in atomic SC units (decimal string on MCP/RPC).
    pub confirmed: u64,
    /// Balance including deterministic mempool adjustments.
    pub pending: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentQuote {
    pub amount_sc: u64,
    pub deadline_blocks: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentActivityItem {
    /// Discriminator: `transfer`, `batch`, `acp_negotiate`, `acp_task`,
    /// `acp_settle`, `acp_revoke`, `sponsor`.
    pub kind: String,
    pub txid: String,
    pub height: u64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchedTransfer {
    pub to: String,
    pub amount_sc: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_shapes_are_byte_stable() {
        let info = AgentInfo {
            agent_id: "agent-a".into(),
            address: "rsc1test".into(),
            chain_id: 3,
        };
        assert_eq!(
            serde_json::to_string(&info).unwrap(),
            r#"{"agent_id":"agent-a","address":"rsc1test","chain_id":3}"#
        );
    }
}
