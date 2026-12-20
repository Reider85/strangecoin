//! `chain://userop/{hash}` — UserOp status resource (S5-mcp-P01).

use serde_json::{json, Value};

use super::MIME;
use crate::{McpBackend, McpError};

pub fn entry() -> Value {
    json!({
        "uri": "chain://userop/{hash}",
        "name": "user operation status",
        "description": "Pool/inclusion state of a UserOperation by its 32-byte hex hash.",
        "mimeType": MIME,
    })
}

pub fn read(backend: &dyn McpBackend, id: &str) -> Result<(String, Value), McpError> {
    let view = backend.user_op_status(id)?;
    Ok((
        MIME.to_string(),
        json!({
            "hash": hex::encode(view.hash),
            "status": view.state,
            "height": view.height,
            "sender": view.sender,
            "nonce": view.nonce,
        }),
    ))
}
