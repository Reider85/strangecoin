//! `get_userop_status` — neutral UserOp lifecycle read (S5-mcp-P01).

use serde_json::{json, Value};

use crate::{McpBackend, McpError};

pub fn schema() -> Value {
    json!({
        "name": "get_userop_status",
        "description": "Status of a UserOperation derived from the isolated pool and the honest tip-only EntryPoint receipt.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "hash": {"type": "string", "description": "32-byte hex UserOp hash"}
            },
            "required": ["hash"]
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "hash": {"type": "string"},
                "status": {"type": "string", "enum": ["pooled", "included", "rejected", "not_found"]},
                "height": {"type": ["integer", "null"]},
                "sender": {"type": ["string", "null"]},
                "nonce": {"type": ["integer", "null"]}
            }
        }
    })
}

pub fn call(backend: &dyn McpBackend, args: &Value) -> Result<Value, McpError> {
    let hash = super::req_str(args, "hash")?;
    let view = backend.user_op_status(hash)?;
    Ok(json!({
        "hash": hex::encode(view.hash),
        "status": view.state,
        "height": view.height,
        "sender": view.sender,
        "nonce": view.nonce,
    }))
}
