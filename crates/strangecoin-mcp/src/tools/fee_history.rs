//! `fee_history` — paginated EIP-1559 fee history (S5-mcp-P01).

use serde_json::{json, Value};
use strangecoin_core::economics::fee_market::{
    effective_gas_price, gas_used_ratio_str, nearest_rank_percentile, tx_gas_limit,
    FEE_HISTORY_BLOCKS,
};
use strangecoin_core::vm::gas::BLOCK_GAS_LIMIT;

use crate::{McpBackend, McpError};

pub fn schema() -> Value {
    json!({
        "name": "fee_history",
        "description": "Paginated EIP-1559 base fee / gas ratio / tip percentile history (pure chain-state derivation).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "blocks": {"type": "integer", "description": "requested span (capped at 16)"},
                "cursor": {"type": "string", "description": "decimal height of the newest block in this page (defaults to tip)"},
                "limit": {"type": "integer", "description": "maximum number of blocks in one page"},
                "percentiles": {"type": "array", "items": {"type": "integer"}, "description": "tip percentiles (default [50])"}
            },
            "required": []
        },
        "outputSchema": {
            "type": "object",
            "properties": {
                "oldestBlock": {"type": "integer"},
                "baseFeePerGas": {"type": "array", "items": {"type": "integer"}},
                "gasUsedRatio": {"type": "array", "items": {"type": "string"}},
                "reward": {"type": "array"},
                "nextCursor": {"type": ["string", "null"]}
            }
        }
    })
}

/// Same derivation as `eth::fee_history` (crates/strangecoin-api/src/eth.rs):
/// gas reservations stand in for non-persisted historical receipts (FBP in
/// ADR-0039). Arrays always hold exactly one row per height in
/// `[oldestBlock..=newest]`: an absent height is zero-padded (`0`, `"0.0000"`,
/// zero rewards) so positional indexing cannot shift (BF-S5-003). No clock, no
/// RNG, no node config in the output.
pub fn call(backend: &dyn McpBackend, args: &Value) -> Result<Value, McpError> {
    let tip = backend
        .tip_header()
        .ok_or_else(|| McpError::NotFound("chain has no tip".into()))?;
    let requested = args.get("blocks").and_then(Value::as_u64).unwrap_or(10);
    if requested == 0 {
        return Err(McpError::InvalidParams("`blocks` must be >= 1".into()));
    }
    let span = requested.min(FEE_HISTORY_BLOCKS as u64);
    let newest = match args.get("cursor").and_then(Value::as_str) {
        Some(cursor) => cursor
            .parse::<u64>()
            .map_err(|err| McpError::InvalidParams(format!("bad `cursor`: {err}")))?,
        None => tip.index,
    };
    if newest > tip.index {
        return Err(McpError::InvalidParams(
            "`cursor` is ahead of the tip".into(),
        ));
    }
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(span)
        .min(span)
        .max(1);
    let first = newest.saturating_add(1).saturating_sub(limit);
    let percentiles: Vec<u64> = args
        .get("percentiles")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|value| {
                    value.as_u64().ok_or_else(|| {
                        McpError::InvalidParams("percentiles must be integers".into())
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?
        .unwrap_or_else(|| vec![50]);

    let mut base_fees = Vec::new();
    let mut ratios = Vec::new();
    let mut rewards = Vec::new();
    for height in first..=newest {
        match backend.block_by_height(height) {
            Some(block) => {
                let base_fee = block.base_fee_per_gas;
                base_fees.push(base_fee);
                let gas: u64 = block
                    .transactions
                    .iter()
                    .filter(|tx| !tx.is_coinbase())
                    .map(tx_gas_limit)
                    .sum();
                ratios.push(gas_used_ratio_str(gas, BLOCK_GAS_LIMIT));
                let mut tips: Vec<u64> = block
                    .transactions
                    .iter()
                    .filter(|tx| !tx.is_coinbase())
                    .map(|tx| effective_gas_price(tx, base_fee).saturating_sub(base_fee))
                    .collect();
                tips.sort_unstable();
                rewards.push(
                    percentiles
                        .iter()
                        .map(|pct| nearest_rank_percentile(&tips, *pct))
                        .collect::<Vec<_>>(),
                );
            }
            // BF-S5-003: keep arrays parallel to `[oldestBlock..=newest]`;
            // skipping the height would shift every later row's index.
            None => {
                base_fees.push(0);
                ratios.push(gas_used_ratio_str(0, BLOCK_GAS_LIMIT));
                rewards.push(vec![0; percentiles.len()]);
            }
        }
    }
    let next_cursor = if first > 0 {
        Some((first - 1).to_string())
    } else {
        None
    };
    Ok(json!({
        "oldestBlock": first,
        "baseFeePerGas": base_fees,
        "gasUsedRatio": ratios,
        "reward": rewards,
        "nextCursor": next_cursor,
    }))
}
