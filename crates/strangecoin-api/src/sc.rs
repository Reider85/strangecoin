//! Strangecoin-specific `sc_*` JSON-RPC methods (S4-core-P01).
//!
//! These expose node facts that have no Ethereum equivalent. Every answer is
//! chain-derived; `sc_getValidatorSet` reports recorded validator deposits with
//! `pos_active: false` (S5-core-P07 / ADR-0042) instead of fabricating a PoS
//! validator set (Stage 7).

use serde_json::{json, Value};

use crate::backend::ChainBackend;
use crate::error::{RpcError, RpcResult};
use crate::eth::{data, decode_quantity, params_array, quantity, transaction_json, user_op_json};

use strangecoin_core::consensus::u256_to_bytes;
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
        "sc_getValidatorSet" => {
            // S5-core-P07: real on-chain deposits with honest active flag.
            let Some(set) = backend.validator_set() else {
                return Ok(json!({
                    "pos_active": false,
                    "available": false,
                    "reason": "staking state is not available on this backend",
                    "validators": [],
                }));
            };
            let validators: Vec<Value> = set
                .validators
                .iter()
                .map(|deposit| {
                    json!({
                        "validator": deposit.validator,
                        "amount": quantity(deposit.amount),
                    })
                })
                .collect();
            Ok(json!({
                "pos_active": set.pos_active,
                "scip_id": set.scip_id,
                "activated": set.activated,
                "activation_height": set.activation_height.map(quantity),
                "validators": validators,
            }))
        }
        "sc_getDeposit" => {
            let validator = args
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("missing validator".into()))?;
            match backend.validator_deposit(validator) {
                Some(deposit) => Ok(json!({
                    "validator": deposit.validator,
                    "amount": quantity(deposit.amount),
                    "deposited": true,
                })),
                None => Ok(json!({
                    "validator": validator,
                    "amount": quantity(0),
                    "deposited": false,
                })),
            }
        }
        "sc_getMempool" => Ok(Value::Array(
            backend
                .mempool_entries()
                .iter()
                .map(|tx| transaction_json(None, tx, None))
                .collect(),
        )),
        "sc_getUserOpPool" => Ok(Value::Array(
            backend
                .user_op_pool_entries()
                .iter()
                .map(|op| user_op_json(&op.hash(), op))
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
        "sc_getScipStatus" => {
            // S5-core-P01 (ADR-0037): every field is chain/registry-derived;
            // keys are inserted into a BTreeMap-backed object so repeated
            // calls serialize byte-identically (determinism #23).
            let raw = args
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("missing scip_id".into()))?;
            let id = decode_quantity("scip_id", raw)?;
            if id > u32::MAX as u64 {
                return Err(RpcError::InvalidParams("scip_id exceeds u32".into()));
            }
            let status = backend
                .scip_status(id as u32)
                .ok_or_else(|| RpcError::NotFound(format!("SCIP-{id} is not tracked")))?;
            let mut object = serde_json::Map::new();
            object.insert("activated".into(), json!(status.activated));
            object.insert(
                "activationHeight".into(),
                status
                    .activation_height
                    .map(|h| Value::String(quantity(h)))
                    .unwrap_or(Value::Null),
            );
            object.insert("consensusVersion".into(), json!(status.consensus_version));
            object.insert(
                "endHeight".into(),
                Value::String(quantity(status.end_height)),
            );
            object.insert(
                "scipId".into(),
                Value::String(quantity(status.scip_id as u64)),
            );
            object.insert(
                "startHeight".into(),
                Value::String(quantity(status.start_height)),
            );
            object.insert("supportBps".into(), json!(status.support_bps));
            object.insert(
                "supportWork".into(),
                Value::String(data(&u256_to_bytes(status.support_work))),
            );
            object.insert("thresholdBps".into(), json!(status.threshold_bps));
            object.insert(
                "totalWork".into(),
                Value::String(data(&u256_to_bytes(status.total_work))),
            );
            object.insert(
                "windowIndex".into(),
                Value::String(quantity(status.window_index)),
            );
            Ok(Value::Object(object))
        }
        "sc_devnetMine" => {
            // S4-core-P04: devnet-only state mutation. Kept in the `sc_*`
            // dispatch because it is a local-tooling escape hatch, never a
            // consensus rule. Regular backends answer `-32044` (honest).
            const DEVNET_MINE_MAX_BLOCKS: u64 = 10_000;
            let count = match args.first() {
                None => 1,
                Some(value) => decode_quantity(
                    "blocks",
                    value.as_str().ok_or_else(|| {
                        RpcError::InvalidParams("blocks must be a hex quantity".into())
                    })?,
                )?,
            };
            if count == 0 || count > DEVNET_MINE_MAX_BLOCKS {
                return Err(RpcError::InvalidParams(format!(
                    "blocks must be in 1..={DEVNET_MINE_MAX_BLOCKS}"
                )));
            }
            let mined = backend.devnet_mine(count)?;
            let hashes: Vec<String> = mined
                .iter()
                .map(|block| format!("0x{}", block.hash))
                .collect();
            Ok(json!({
                "from": mined.first().map(|b| quantity(b.index)),
                "to": mined.last().map(|b| quantity(b.index)),
                "count": mined.len(),
                "hashes": hashes,
            }))
        }
        "sc_getEmissionInfo" => {
            // S5-core-P02 (ADR-0038): all fields come from a pure forecast;
            // keys are inserted into a BTreeMap-backed object so repeated
            // calls serialize byte-identically (determinism #23).
            let raw = args.first().and_then(Value::as_str).unwrap_or("latest");
            let height = if raw == "latest" {
                backend
                    .tip_height()
                    .ok_or_else(|| RpcError::NotFound("chain has no tip".into()))?
            } else {
                decode_quantity("height", raw)?
            };
            let info = backend
                .emission_info(height)
                .ok_or_else(|| RpcError::NotFound("emission info unavailable".into()))?;
            let mut object = serde_json::Map::new();
            object.insert(
                "activationHeight".into(),
                info.activation_height
                    .map(|h| Value::String(quantity(h)))
                    .unwrap_or(Value::Null),
            );
            object.insert(
                "blockReward".into(),
                Value::String(quantity(info.block_reward)),
            );
            object.insert("height".into(), Value::String(quantity(info.height)));
            object.insert("phase".into(), Value::String(info.phase.to_string()));
            object.insert("tailRateDen".into(), json!(info.tail_rate_den));
            object.insert("tailRateNum".into(), json!(info.tail_rate_num));
            object.insert(
                "totalSupply".into(),
                Value::String(quantity(info.total_supply)),
            );
            Ok(Value::Object(object))
        }
        "sc_sendSealedTransaction" => {
            // S5-core-P04 (ADR-0040 §6): raw canonical signed-transaction
            // wire bytes of a `Sealed` carrier. Decode and pre-decryption
            // admission happen before any decrypt work; errors are typed.
            let raw = args
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("missing sealed envelope hex".into()))?;
            let stripped = raw.strip_prefix("0x").unwrap_or(raw);
            let bytes = hex::decode(stripped)
                .map_err(|_| RpcError::InvalidParams("sealed envelope is not hex".into()))?;
            let sealed = strangecoin_core::mempool::encrypted::decode_sealed_envelope(&bytes)
                .map_err(|err| RpcError::InvalidTransaction(format!("{err}")))?;
            let txid = backend.submit_sealed(sealed)?;
            Ok(json!(data(&txid)))
        }
        "sc_getSealedTransaction" => {
            let raw = args
                .first()
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("missing sealed txid".into()))?;
            let stripped = raw.strip_prefix("0x").unwrap_or(raw);
            let bytes = hex::decode(stripped)
                .map_err(|_| RpcError::InvalidParams("sealed txid is not hex".into()))?;
            let txid: [u8; 32] = bytes
                .try_into()
                .map_err(|_| RpcError::InvalidParams("sealed txid must be 32 bytes".into()))?;
            let status = backend
                .sealed_status(&txid)
                .ok_or_else(|| RpcError::NotFound("sealed transaction not found".into()))?;
            // BTreeMap-backed object: repeated calls serialize identically.
            let mut object = serde_json::Map::new();
            object.insert(
                "gasUsed".into(),
                status
                    .gas_used
                    .map(|g| Value::String(quantity(g)))
                    .unwrap_or(Value::Null),
            );
            object.insert(
                "revealHeight".into(),
                status
                    .reveal_height
                    .map(|h| Value::String(quantity(h)))
                    .unwrap_or(Value::Null),
            );
            object.insert(
                "sealedHeight".into(),
                status
                    .sealed_height
                    .map(|h| Value::String(quantity(h)))
                    .unwrap_or(Value::Null),
            );
            object.insert(
                "sealedTxid".into(),
                Value::String(data(&status.sealed_txid)),
            );
            object.insert("state".into(), Value::String(status.state));
            Ok(Value::Object(object))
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
    fn validator_set_is_honest_and_chain_derived() {
        let backend = MockChainBackend::default();
        let result = dispatch("sc_getValidatorSet", None, &backend).unwrap();
        assert_eq!(result["pos_active"], false);
        assert_eq!(result["activated"], false);
        assert_eq!(result["validators"], json!([]));

        let mut backend = MockChainBackend::default();
        backend.accounts.insert(
            strangecoin_core::stake_account_key("sc1validator"),
            strangecoin_core::Account::eoa(1000, 0),
        );
        let result = dispatch("sc_getValidatorSet", None, &backend).unwrap();
        assert_eq!(result["pos_active"], false);
        assert_eq!(result["validators"][0]["validator"], "sc1validator");
        assert_eq!(result["validators"][0]["amount"], "0x3e8");
        let deposit = dispatch("sc_getDeposit", Some(&json!(["sc1validator"])), &backend).unwrap();
        assert_eq!(deposit["deposited"], true);
        assert_eq!(deposit["amount"], "0x3e8");
        let missing = dispatch("sc_getDeposit", Some(&json!(["sc1missing"])), &backend).unwrap();
        assert_eq!(missing["deposited"], false);
        assert_eq!(missing["amount"], "0x0");
    }

    #[test]
    fn scip_status_is_honestly_unavailable_on_a_mock_backend() {
        let backend = MockChainBackend::default();
        let error = dispatch("sc_getScipStatus", Some(&json!(["0x3"])), &backend).unwrap_err();
        assert_eq!(error.code(), -32043);
    }

    #[test]
    fn scip_status_rejects_missing_and_oversized_ids() {
        let backend = MockChainBackend::default();
        assert_eq!(
            dispatch("sc_getScipStatus", None, &backend)
                .unwrap_err()
                .code(),
            -32602
        );
        assert_eq!(
            dispatch("sc_getScipStatus", Some(&json!(["0x100000000"])), &backend)
                .unwrap_err()
                .code(),
            -32602
        );
    }

    #[test]
    fn devnet_mine_is_unsupported_on_a_regular_backend() {
        let backend = MockChainBackend::default();
        let error = dispatch("sc_devnetMine", Some(&json!(["0x1"])), &backend).unwrap_err();
        assert_eq!(error.code(), -32044);
        assert!(error.to_string().contains("local devnet"));
    }

    #[test]
    fn devnet_mine_rejects_zero_and_absurd_counts() {
        let backend = MockChainBackend::default();
        for count in ["0x0", "0x2711"] {
            let error = dispatch("sc_devnetMine", Some(&json!([count])), &backend).unwrap_err();
            assert_eq!(error.code(), -32602);
        }
    }

    #[test]
    fn emission_info_is_honestly_unavailable_on_a_mock_backend() {
        let backend = MockChainBackend::default();
        let error = dispatch("sc_getEmissionInfo", Some(&json!(["0x1"])), &backend).unwrap_err();
        assert_eq!(error.code(), -32043);
    }

    #[test]
    fn emission_info_rejects_malformed_height() {
        let backend = MockChainBackend::default();
        let error = dispatch("sc_getEmissionInfo", Some(&json!(["nope"])), &backend).unwrap_err();
        assert_eq!(error.code(), -32602);
    }
}
