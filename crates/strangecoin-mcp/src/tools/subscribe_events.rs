//! `subscribe_events(filter)` — spec §2.7. Transport split: on **stdio** the
//! filter is handed to the serve loop, which pushes signed notifications on
//! stdout; on **HTTP+SSE** the ack points at the SSE endpoint (events flow
//! on `GET /mcp/events`, filter travels as query params there).

use serde_json::{json, Value};

use crate::{opt_u64, EventFilter, McpError, McpServer, RequestCtx, TransportKind};

pub fn schema() -> Value {
    json!({
        "name": "subscribe_events",
        "description": "Subscribe to chain events via SSE stream.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "filter": {
                    "type": "object",
                    "properties": {
                        "event_types": {"type": "array", "items": {"type": "string", "enum": ["BlockApplied", "TxConfirmed", "EventLog", "FeeDelta", "UserOpLifecycle", "EscrowFeeContext"]}},
                        "addresses": {"type": "array", "items": {"type": "string"}},
                        "event_sigs": {"type": "array", "items": {"type": "string"}}
                    }
                },
                "from_height": {"type": "integer", "minimum": 0, "description": "replay history from this block height (inclusive)"},
                "cursor": {"type": "integer", "minimum": 0, "description": "opaque continuation cursor returned as nextCursor"},
                "limit": {"type": "integer", "minimum": 1, "description": "history page size, capped by [mcp] max_page"}
            }
        },
        "outputSchema": {
            "type": "object",
            "description": "SSE stream — each event is one JSON object",
            "properties": {
                "event_type": {"type": "string"},
                "data": {"type": "object"}
            }
        }
    })
}

fn parse_filter(args: &Value) -> Result<EventFilter, McpError> {
    let Some(filter) = args.get("filter") else {
        return Ok(EventFilter::default());
    };
    let list = |key: &str| -> Result<Option<Vec<String>>, McpError> {
        match filter.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_string).ok_or_else(|| {
                        McpError::InvalidParams(format!("`filter.{key}` items must be strings"))
                    })
                })
                .collect::<Result<Vec<String>, McpError>>()
                .map(Some),
            Some(_) => Err(McpError::InvalidParams(format!(
                "`filter.{key}` must be an array of strings"
            ))),
        }
    };
    EventFilter::from_parts(
        list("event_types")?,
        list("addresses")?,
        list("event_sigs")?,
    )
}

pub fn call(server: &McpServer, ctx: &RequestCtx, args: &Value) -> Result<Value, McpError> {
    let filter = parse_filter(args)?;
    let from_height = opt_u64(args, "from_height")?;
    let cursor = opt_u64(args, "cursor")?;
    let limit = match opt_u64(args, "limit")? {
        Some(limit) if limit > server.limits().max_page as u64 => {
            return Err(McpError::TooLarge(format!(
                "requested history page exceeds [mcp] max_page {}",
                server.limits().max_page
            )))
        }
        Some(limit) => limit as usize,
        None => server.limits().max_page,
    };
    let replay_requested = from_height.is_some() || cursor.is_some() || args.get("limit").is_some();
    let mut output = match ctx.transport {
        TransportKind::Stdio => {
            ctx.set_subscription(filter);
            json!({ "subscribed": true })
        }
        TransportKind::HttpSse => json!({
            "subscribed": true,
            "stream": "/mcp/events",
            "note": "connect GET /mcp/events with your SSE session id; \
                     filter via ?types=&addresses=&event_sigs= query params"
        }),
        TransportKind::StreamableHttp => {
            ctx.set_subscription(filter);
            json!({
                "subscribed": true,
                "stream": "/mcp/stream",
                "note": "the POST answer continues as SSE; resume with Last-Event-ID \
                         or reconnect with GET /mcp/stream?last_event_id=..."
            })
        }
    };
    if replay_requested {
        let (events, next_cursor) = server.history().page(from_height, cursor, limit);
        output["events"] = json!(events);
        if let Some(next) = next_cursor {
            output["nextCursor"] = json!(next);
        }
    }
    Ok(output)
}
