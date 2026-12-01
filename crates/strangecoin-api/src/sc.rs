//! Strangecoin-specific `sc_*` JSON-RPC methods (S4-core-P01).
//!
//! These expose node facts that have no Ethereum equivalent. Every answer is
//! chain-derived; `sc_getValidatorSet` explicitly reports that PoS is not
//! active (Stage 7) instead of fabricating a validator set.

use serde_json::{json, Value};

use crate::backend::ChainBackend;
use crate::error::{RpcError, RpcResult};
use crate::eth::{data, decode_quantity, params_array, quantity, transaction_json};

use strangecoin_core::state::witness::serialize_state_witness;

/// Dispatch one `sc_*` method.
pub fn dispatch(
    method: &str,
    params: Option<&Value>,
    backend: &dyn ChainBackend,
) -> RpcResult<Value> {
    let args = params_array(params)?;
    match method {
        "sc_getTip" => {
            let Some(height) = backend.tip_height() else {
                return Ok(Value::Null);
            };
            let block = backend.block_by_height(height);
            Ok(json!({
                "height": quantity(height),
                "hash": block.as_ref().map(|b| format!("0x{}", b.hash)),
                "chainId": backend.chain_id(),
                "stateRoot": block.as_ref().map(|b| data(&b.state_root)),
                "transactionsRoot": block.as_ref().map(|b| data(&b.tx_root)),
            }))
        }
        "sc_getValidatorSet" => Ok(json!({
            // PoW-only node: no validator set exists (Stage 7 / SCIP-gated).
            "active": false,
            "reason": "PoS is not active (Stage 7)",
            "validators": [],
        })),
        "sc_getMempool" => Ok(Value::Array(
            backend
                .mempool_entries()
                .iter()
                .map(|tx| transaction_json(None, tx, None))
                .collect(),
        )),
        "sc_getWitness" => {
            let raw = args
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("missing height".into()))?;
            let height = if raw == "latest" {
                backend
                    .tip_height()
                    .ok_or_else(|| RpcError::NotFound("chain has no tip".into()))?
            } else {
                decode_quantity("height", raw)?
            };
            let witness = backend.witness(height)?;
            Ok(json!({
                "height": quantity(height),
                "formatVersion": 1,
                "witness": data(&serialize_state_witness(&witness)),
            }))
        }
        other => Err(RpcError::MethodNotFound(format!(
            "unknown sc method `{other}`"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockChainBackend;

    #[test]
    fn validator_set_is_honestly_empty() {
        let backend = MockChainBackend::default();
        let result = dispatch("sc_getValidatorSet", None, &backend).unwrap();
        assert_eq!(result["active"], false);
        assert_eq!(result["validators"], json!([]));
    }
}
