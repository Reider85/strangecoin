//! `paymaster_quote` — read-only sponsorship quote (S5-mcp-P01).

use serde_json::{json, Value};
use strangecoin_core::aa::decode_user_op;

use crate::{McpBackend, McpError};

pub fn schema() -> Value {
    json!({
        "name": "paymaster_quote",
        "description": "Read-only sponsor quote: deposit, quota, policy verdict. Never consumes quota.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "agent": {"type": "string", "description": "agent id whose deposit/quota is inspected"},
                "op": {"type": "string", "description": "hex-encoded canonical UserOperation bytes"}
            },
            "required": ["agent", "op"]
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "contract": {"type": "string"},
                "agent": {"type": "string"},
                "deposit": {"type": "integer"},
                "floor": {"type": "integer"},
                "quota_used": {"type": "integer"},
                "quota_limit": {"type": "integer"},
                "window": {"type": "integer"},
                "max_gas_per_op": {"type": "integer"},
                "verdict": {"type": "string", "enum": ["ok", "insufficient_deposit", "quota_exhausted", "policy_denied", "unavailable"]}
            }
        }
    })
}

pub fn call(backend: &dyn McpBackend, args: &Value) -> Result<Value, McpError> {
    let agent = super::req_str(args, "agent")?;
    let raw = super::req_str(args, "op")?;
    let bytes = super::decode_hex("op", raw)?;
    let op = decode_user_op(&bytes)
        .map_err(|err| McpError::InvalidParams(format!("cannot decode UserOperation: {err}")))?;
    let view = backend.paymaster_quote(agent, &op)?;
    Ok(json!({
        "contract": view.contract,
        "agent": view.agent,
        "deposit": view.deposit,
        "floor": view.floor,
        "quota_used": view.quota_used,
        "quota_limit": view.quota_limit,
        "window": view.window,
        "max_gas_per_op": view.max_gas_per_op,
        "verdict": view.verdict,
    }))
}
