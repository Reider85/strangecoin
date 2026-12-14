//! `estimate_fee(tx)` — spec 2.6, S5-core-P03 honesty closeout.
//!
//! The gas estimate is a real VM dry-run (transfer = fixed cost, call =
//! discarded frame, create = block budget upper bound) and the price is the
//! EIP-1559 base fee plus the median tip of the committed tip block. Both are
//! pure functions of chain state; no hardcoded price constant remains.

use serde_json::{json, Value};
use strangecoin_core::economics::fee_market::{
    effective_gas_price, nearest_rank_percentile, FEE_MARKET_CONSENSUS_VERSION, TRANSFER_GAS_COST,
};
use strangecoin_core::vm::gas::BLOCK_GAS_LIMIT;

use super::call_contract::build_calldata;
use crate::{McpBackend, McpError};

pub fn schema() -> Value {
    json!({
        "name": "estimate_fee",
        "description": "Estimate gas and EIP-1559 fee for a transaction (base fee + suggested tip).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "tx": {
                    "type": "object",
                    "properties": {
                        "type": {"type": "string", "enum": ["transfer", "call", "create"]},
                        "to": {"type": "string"},
                        "amount": {"type": "string"},
                        "method": {"type": "string"},
                        "args": {"type": "array"},
                        "calldata": {"type": "string"}
                    },
                    "required": ["type"]
                }
            },
            "required": ["tx"]
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "gas_units": {"type": "integer"},
                "fee_sc": {"type": "string"},
                "base_fee_per_gas": {"type": "integer"},
                "suggested_tip_per_gas": {"type": "integer"},
                "fee_market_active": {"type": "boolean"}
            }
        }
    })
}

/// Deterministic fee quote from the committed tip: base fee from the header,
/// median priority tip from that block's transactions (no clock/RNG/oracle).
pub fn fee_quote(backend: &dyn McpBackend) -> (u64, u64, bool) {
    let header = match backend.tip_header() {
        Some(header) => header,
        None => return (0, 0, false),
    };
    let active = header.consensus_version >= FEE_MARKET_CONSENSUS_VERSION;
    if !active {
        return (0, 0, false);
    }
    let base_fee = header.base_fee_per_gas;
    let mut tips: Vec<u64> = backend
        .block_by_height(header.index)
        .map(|block| {
            block
                .transactions
                .iter()
                .filter(|tx| !tx.is_coinbase())
                .map(|tx| effective_gas_price(tx, base_fee).saturating_sub(base_fee))
                .collect()
        })
        .unwrap_or_default();
    tips.sort_unstable();
    (base_fee, nearest_rank_percentile(&tips, 50), true)
}

pub fn call(backend: &dyn McpBackend, args: &Value) -> Result<Value, McpError> {
    let tx = args
        .get("tx")
        .ok_or_else(|| McpError::InvalidParams("missing `tx` object".into()))?;
    let kind = tx
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| McpError::InvalidParams("missing `tx.type`".into()))?;

    let gas_units = match kind {
        "transfer" => TRANSFER_GAS_COST,
        "call" => {
            let to = tx
                .get("to")
                .and_then(Value::as_str)
                .ok_or_else(|| McpError::InvalidParams("`tx.to` required for type=call".into()))?;
            strangecoin_core::address::decode_address(to)
                .map_err(|err| McpError::InvalidParams(format!("invalid `tx.to`: {err}")))?;
            let calldata = build_calldata(tx)?;
            backend
                .call_contract(to, calldata, BLOCK_GAS_LIMIT)?
                .gas_used
        }
        "create" => BLOCK_GAS_LIMIT,
        other => {
            return Err(McpError::InvalidParams(format!(
                "unknown `tx.type` `{other}` (expected transfer|call|create)"
            )))
        }
    };

    let (base_fee, tip, active) = fee_quote(backend);
    let unit_price = base_fee.saturating_add(tip);
    Ok(json!({
        "gas_units": gas_units,
        "fee_sc": gas_units.saturating_mul(unit_price).to_string(),
        "base_fee_per_gas": base_fee,
        "suggested_tip_per_gas": tip,
        "fee_market_active": active,
        "transfer_gas_cost": TRANSFER_GAS_COST,
    }))
}
