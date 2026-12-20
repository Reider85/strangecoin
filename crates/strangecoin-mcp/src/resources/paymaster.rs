//! `chain://paymaster/{addr}` — paymaster policy resource (S5-mcp-P01).

use serde_json::{json, Value};

use super::MIME;
use crate::{McpBackend, McpError};

pub fn entry() -> Value {
    json!({
        "uri": "chain://paymaster/{address}",
        "name": "paymaster policy",
        "description": "Read-only operator policy for the configured paymaster contract.",
        "mimeType": MIME,
    })
}

pub fn read(backend: &dyn McpBackend, address: &str) -> Result<(String, Value), McpError> {
    let view = backend.paymaster_info()?;
    if view.contract != address {
        return Err(McpError::NotFound(format!(
            "paymaster `{address}` is not configured (configured: `{}`)",
            view.contract
        )));
    }
    Ok((
        MIME.to_string(),
        json!({
            "contract": view.contract,
            "enabled": view.enabled,
            "deposit_floor": view.floor,
            "quota_window_blocks": view.window_blocks,
            "per_agent_quota": view.per_agent_quota,
            "max_gas_per_op": view.max_gas_per_op,
            "whitelist": view.whitelist,
            "allowed_methods": view.allowed_methods,
            "rate_limit_per_minute": view.rate_limit_per_minute,
        }),
    ))
}
