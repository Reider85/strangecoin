//! `submit_userop` — session-gated UserOperation write tool (S5-mcp-P01).

use serde_json::{json, Value};
use strangecoin_core::aa::{decode_user_op, user_op_hash};

use super::{decode_hex, opt_str};
use crate::session::SessionPermission;
use crate::{McpBackend, McpError, SessionAuthorizer};

pub fn schema() -> Value {
    json!({
        "name": "submit_userop",
        "description": "Submit a UserOperation to the isolated pool (write tool, session required on every transport).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "user_op": {"type": "string", "description": "hex-encoded canonical UserOperation bytes"},
                "session_token": {"type": "string", "description": "AI-P06 session token; required on every transport"}
            },
            "required": ["user_op", "session_token"]
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "user_op_hash": {"type": "string"},
                "status": {"type": "string", "enum": ["pooled", "rejected"]},
                "reason": {"type": "string", "description": "present if status=rejected"}
            }
        }
    })
}

pub fn call(
    backend: &dyn McpBackend,
    args: &Value,
    authorizer: &dyn SessionAuthorizer,
) -> Result<Value, McpError> {
    let token = opt_str(args, "session_token").ok_or_else(|| {
        McpError::Rejected(
            "submit_userop requires a `session_token` (fail-closed on all transports)".into(),
        )
    })?;
    authorizer.authorize(token, SessionPermission::SubmitTransaction)?;
    let raw = super::req_str(args, "user_op")?;
    let bytes = decode_hex("user_op", raw)?;
    let op = decode_user_op(&bytes)
        .map_err(|err| McpError::InvalidParams(format!("cannot decode UserOperation: {err}")))?;
    let id = user_op_hash(&op);
    match backend.submit_user_op(op) {
        Ok(queued) => Ok(json!({
            "user_op_hash": hex::encode(queued),
            "status": "pooled",
        })),
        Err(err) => Ok(json!({
            "user_op_hash": hex::encode(id),
            "status": "rejected",
            "reason": err.to_string(),
        })),
    }
}
