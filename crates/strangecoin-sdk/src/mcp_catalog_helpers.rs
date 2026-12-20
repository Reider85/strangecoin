//! Typed MCP argument builders derived from the generated catalog (AI-P09).

use serde_json::{json, Value};

use crate::error::{Result, SdkError};
use crate::mcp_catalog::{tool_required, MCP_RESOURCE_URIS, MCP_TOOL_NAMES};

pub fn tool_args(name: &str, args: Value) -> Result<Value> {
    for field in tool_required(name) {
        if args.get(field).is_none() {
            return Err(SdkError::Mcp(format!(
                "tool `{name}` requires field `{field}`"
            )));
        }
    }
    Ok(args)
}

pub fn get_block(height: Option<u64>, hash: Option<&str>) -> Result<(&'static str, Value)> {
    let args = match (height, hash) {
        (Some(height), None) => json!({ "height": height }),
        (None, Some(hash)) => json!({ "hash": hash }),
        _ => {
            return Err(SdkError::Mcp(
                "get_block needs exactly one of height/hash".into(),
            ))
        }
    };
    Ok((MCP_TOOL_NAMES[0], args))
}

pub fn get_balance(address: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[1],
        tool_args(MCP_TOOL_NAMES[1], json!({ "address": address }))?,
    ))
}

pub fn get_nonce(address: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[2],
        tool_args(MCP_TOOL_NAMES[2], json!({ "address": address }))?,
    ))
}

pub fn submit_tx(signed_tx_bytes: &str, session_token: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[3],
        tool_args(
            MCP_TOOL_NAMES[3],
            json!({ "signed_tx_bytes": signed_tx_bytes, "session_token": session_token }),
        )?,
    ))
}

pub fn call_contract(
    address: &str,
    method: &str,
    args: Value,
    calldata: Option<&str>,
) -> Result<(&'static str, Value)> {
    let mut value = json!({ "address": address, "method": method, "args": args });
    if let Some(calldata) = calldata {
        value
            .as_object_mut()
            .expect("call_contract args is an object")
            .insert("calldata".into(), json!(calldata));
    }
    Ok((MCP_TOOL_NAMES[4], tool_args(MCP_TOOL_NAMES[4], value)?))
}

pub fn estimate_fee(tx: Value) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[5],
        tool_args(MCP_TOOL_NAMES[5], json!({ "tx": tx }))?,
    ))
}

pub fn subscribe_events(
    filter: Value,
    from_height: u64,
    cursor: Option<u64>,
    limit: Option<u64>,
) -> Result<(&'static str, Value)> {
    let mut args = json!({ "filter": filter, "from_height": from_height });
    if let Some(cursor) = cursor {
        args.as_object_mut()
            .expect("subscribe_events args is an object")
            .insert("cursor".into(), json!(cursor));
    }
    if let Some(limit) = limit {
        args.as_object_mut()
            .expect("subscribe_events args is an object")
            .insert("limit".into(), json!(limit));
    }
    Ok((MCP_TOOL_NAMES[6], args))
}

// S5-mcp-P01 economy helpers — new tool names are appended in registry order
// so the original 0..6 indices above stay stable (ADR-0029 amendments 14/15).
pub fn fee_history(
    blocks: u64,
    cursor: Option<&str>,
    limit: Option<u64>,
) -> Result<(&'static str, Value)> {
    let mut args = json!({ "blocks": blocks });
    if let Some(cursor) = cursor {
        args.as_object_mut()
            .expect("fee_history args is an object")
            .insert("cursor".into(), json!(cursor));
    }
    if let Some(limit) = limit {
        args.as_object_mut()
            .expect("fee_history args is an object")
            .insert("limit".into(), json!(limit));
    }
    Ok((MCP_TOOL_NAMES[7], args))
}

pub fn get_userop_status(hash: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[8],
        tool_args(MCP_TOOL_NAMES[8], json!({ "hash": hash }))?,
    ))
}

pub fn paymaster_quote(agent: &str, op: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[9],
        tool_args(MCP_TOOL_NAMES[9], json!({ "agent": agent, "op": op }))?,
    ))
}

pub fn submit_userop(user_op: &str, session_token: &str) -> Result<(&'static str, Value)> {
    Ok((
        MCP_TOOL_NAMES[10],
        tool_args(
            MCP_TOOL_NAMES[10],
            json!({ "user_op": user_op, "session_token": session_token }),
        )?,
    ))
}

pub fn resource_uri(kind: &str, id: Option<&str>) -> Result<String> {
    let template = match kind {
        "tip" => MCP_RESOURCE_URIS[0],
        "block" => MCP_RESOURCE_URIS[1],
        "tx" => MCP_RESOURCE_URIS[2],
        "contract" => MCP_RESOURCE_URIS[3],
        "fees" => MCP_RESOURCE_URIS[4],
        "userop" => MCP_RESOURCE_URIS[5],
        "paymaster" => MCP_RESOURCE_URIS[6],
        _ => return Err(SdkError::Mcp(format!("unknown resource kind `{kind}`"))),
    };
    match (template.contains('{'), id) {
        (false, _) => Ok(template.to_string()),
        (true, Some(id)) => Ok(template
            .replace("{height_or_hash}", id)
            .replace("{txid}", id)
            .replace("{hash}", id)
            .replace("{address}", id)),
        (true, None) => Err(SdkError::Mcp(format!("resource `{kind}` needs an id"))),
    }
}
