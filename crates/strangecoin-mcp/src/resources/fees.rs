//! `chain://fees` — current EIP-1559 fee market snapshot (S5-mcp-P01).

use serde_json::{json, Value};

use super::MIME;
use crate::{tools::estimate_fee, McpBackend, McpError};

pub fn entry() -> Value {
    json!({
        "uri": "chain://fees",
        "name": "fee market",
        "description": "Current base fee, suggested priority tip and activation state.",
        "mimeType": MIME,
    })
}

pub fn read(backend: &dyn McpBackend) -> Result<(String, Value), McpError> {
    let (base_fee, suggested_tip, active) = estimate_fee::fee_quote(backend);
    Ok((
        MIME.to_string(),
        json!({
            "base_fee_per_gas": base_fee,
            "suggested_tip_per_gas": suggested_tip,
            "max_fee_per_gas": base_fee.saturating_add(suggested_tip),
            "fee_market_active": active,
        }),
    ))
}
