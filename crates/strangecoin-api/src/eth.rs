//! `eth_*` JSON-RPC methods (S4-core-P01).
//!
//! Pure translation layer: params → backend reads → canonical JSON.
//! Every output is a pure function of chain state (invariant #23): no wall
//! clock, no RNG, no map iteration order leaks. Fields that Strangecoin does
//! not persist (historical receipts, logs bloom, total difficulty) are
//! `null` — never fabricated (honesty rule).

use serde_json::{json, Value};

use crate::backend::{ChainBackend, ConfirmedTx};
use crate::error::{RpcError, RpcResult};

use strangecoin_core::economics::fee_market::{
    effective_gas_price, gas_used_ratio_str, nearest_rank_percentile, tx_gas_limit,
    FEE_HISTORY_BLOCKS, FEE_MARKET_CONSENSUS_VERSION,
};
use strangecoin_core::serialize::{deserialize_transaction_signed, txid};
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::{TxStatus, BLOCK_GAS_LIMIT};

/// Decode a `0x`-prefixed (or bare) hex string.
pub fn decode_hex(field: &str, value: &str) -> RpcResult<Vec<u8>> {
    hex::decode(value.strip_prefix("0x").unwrap_or(value))
        .map_err(|err| RpcError::InvalidParams(format!("bad {field} hex: {err}")))
}

/// Decode a JSON-RPC quantity (`0x`-prefixed hex, canonical lowercase).
pub fn decode_quantity(field: &str, value: &str) -> RpcResult<u64> {
    let raw = value.strip_prefix("0x").unwrap_or(value);
    if raw.is_empty() || raw.len() > 16 {
        return Err(RpcError::InvalidParams(format!("bad {field} quantity")));
    }
    u64::from_str_radix(raw, 16)
        .map_err(|_| RpcError::InvalidParams(format!("bad {field} quantity")))
}

/// Format an integer as a canonical JSON-RPC quantity.
pub fn quantity(value: u64) -> String {
    format!("0x{value:x}")
}

/// Format bytes as canonical `0x`-lowercase hex data.
pub fn data(bytes: &[u8]) -> String {
    format!("0x{}", hex::encode(bytes))
}

/// Decode a 32-byte hash parameter.
pub fn hash32(field: &str, value: &str) -> RpcResult<[u8; 32]> {
    let bytes = decode_hex(field, value)?;
    bytes
        .as_slice()
        .try_into()
        .map_err(|_| RpcError::InvalidParams(format!("{field} must be 32 bytes")))
}

pub fn params_array(params: Option<&Value>) -> RpcResult<Vec<Value>> {
    match params {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(values)) => Ok(values.clone()),
        Some(_) => Err(RpcError::InvalidParams("params must be an array".into())),
    }
}

fn required<'a>(params: &'a [Value], index: usize, name: &str) -> RpcResult<&'a Value> {
    params
        .get(index)
        .ok_or_else(|| RpcError::InvalidParams(format!("missing {name}")))
}

fn as_str<'a>(value: &'a Value, name: &str) -> RpcResult<&'a str> {
    value
        .as_str()
        .ok_or_else(|| RpcError::InvalidParams(format!("{name} must be a string")))
}

fn resolve_height(tag: &str, backend: &dyn ChainBackend) -> RpcResult<Option<u64>> {
    match tag {
        "latest" | "pending" => Ok(backend.tip_height()),
        "earliest" => Ok(Some(0)),
        other => Ok(Some(decode_quantity("blockNumber", other)?)),
    }
}

/// Deterministic fee inputs from the committed tip block: base fee from the
/// header, priority tips from that block's transactions. No clock, no RNG,
/// no oracle. Before SCIP-3 activation the quote is honestly zero.
fn fee_inputs(backend: &dyn ChainBackend) -> (u64, Vec<u64>, bool) {
    let tip = match backend.tip_height() {
        Some(height) => height,
        None => return (0, Vec::new(), false),
    };
    let block = match backend.block_by_height(tip) {
        Some(block) => block,
        None => return (0, Vec::new(), false),
    };
    let active = block.consensus_version >= FEE_MARKET_CONSENSUS_VERSION;
    let base_fee = block.base_fee_per_gas;
    let tips: Vec<u64> = block
        .transactions
        .iter()
        .filter(|tx| !tx.is_coinbase())
        .map(|tx| effective_gas_price(tx, base_fee).saturating_sub(base_fee))
        .collect();
    (base_fee, tips, active)
}

/// `eth_gasPrice` / `eth_maxPriorityFeePerGas` input: median tip of the tip
/// block (fixed nearest-rank percentile over a sorted integer sample).
pub fn suggested_tip(backend: &dyn ChainBackend) -> u64 {
    let (_base, mut tips, active) = fee_inputs(backend);
    if !active {
        return 0;
    }
    tips.sort_unstable();
    nearest_rank_percentile(&tips, 50)
}

pub fn gas_price(backend: &dyn ChainBackend) -> u64 {
    let (base, _, active) = fee_inputs(backend);
    if active {
        base.saturating_add(suggested_tip(backend))
    } else {
        0
    }
}

/// `eth_feeHistory` over at most [`FEE_HISTORY_BLOCKS`] recent blocks.
///
/// FBP (ADR-0039): historical receipts are not persisted (ADR-0024 tip-only),
/// so `gasUsedRatio` is derived from the deterministic per-transaction gas
/// reservations in each block body. The base-fee adjustment itself still uses
/// actual receipt gas during validation. Arrays hold exactly one row per height
/// in `[oldestBlock..=newest]`: an absent height is zero-padded (`"0x0"`,
/// `"0.0000"`, `"0x0"` rewards) so positional indexing cannot shift (BF-S5-003,
/// mirrored by MCP `fee_history`). All outputs are integer-derived and
/// byte-identical across runs.
pub fn fee_history(backend: &dyn ChainBackend, count: u64, percentiles: &[u64]) -> Value {
    let newest = backend.tip_height().unwrap_or(0);
    let span = count
        .min(FEE_HISTORY_BLOCKS as u64)
        .min(newest.saturating_add(1));
    let first = newest.saturating_add(1).saturating_sub(span);
    let mut base_fees = Vec::new();
    let mut ratios = Vec::new();
    let mut rewards: Vec<Vec<Value>> = Vec::new();
    for height in first..=newest {
        match backend.block_by_height(height) {
            Some(block) => {
                let base_fee = block.base_fee_per_gas;
                base_fees.push(Value::String(quantity(base_fee)));
                let gas: u64 = block
                    .transactions
                    .iter()
                    .filter(|tx| !tx.is_coinbase())
                    .map(tx_gas_limit)
                    .sum();
                ratios.push(Value::String(gas_used_ratio_str(gas, BLOCK_GAS_LIMIT)));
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
                        .map(|pct| Value::String(quantity(nearest_rank_percentile(&tips, *pct))))
                        .collect(),
                );
            }
            // BF-S5-003: keep arrays parallel to `[oldestBlock..=newest]`;
            // skipping the height would shift every later row's index.
            None => {
                base_fees.push(Value::String(quantity(0)));
                ratios.push(Value::String(gas_used_ratio_str(0, BLOCK_GAS_LIMIT)));
                rewards.push(
                    percentiles
                        .iter()
                        .map(|_| Value::String(quantity(0)))
                        .collect(),
                );
            }
        }
    }
    let oldest = first.min(newest);
    json!({
        "oldestBlock": quantity(oldest),
        "baseFeePerGas": base_fees,
        "gasUsedRatio": ratios,
        "reward": rewards,
    })
}

fn status_hex(status: TxStatus) -> &'static str {
    match status {
        TxStatus::Success => "0x1",
        // S5-core-P04: sealed carriers are not terminal success; pending
        // inclusion-open and invalid decrypt both map to the non-success
        // status (the typed `sc_getSealedTransaction` reports the detail).
        TxStatus::Reverted
        | TxStatus::OutOfGas
        | TxStatus::Failed
        | TxStatus::SealedPending
        | TxStatus::SealedInvalid => "0x0",
    }
}

/// Serialize one confirmed or pending transaction.
pub fn transaction_json(
    entry: Option<&ConfirmedTx>,
    tx: &Transaction,
    block_hash: Option<&str>,
) -> Value {
    let hash = data(&txid(tx));
    let signature = tx.signature();
    let (v, r, s) = if signature.len() == 65 {
        (
            quantity(u64::from(signature[64]) + 27),
            data(&signature[..32]),
            data(&signature[32..64]),
        )
    } else {
        ("0x0".to_string(), "0x".to_string(), "0x".to_string())
    };
    let input = match tx {
        Transaction::Transfer(_) => "0x".to_string(),
        Transaction::Create(create) => {
            data(&[create.init_code.clone(), create.init_args.clone()].concat())
        }
        Transaction::Call(call) => data(&call.data),
        // Honest view: sealed bytes stay opaque; a reveal shows its public
        // plaintext (ADR-0040 §5).
        Transaction::Sealed(sealed) => data(&sealed.ciphertext),
        Transaction::Reveal(reveal) => data(&reveal.plaintext),
        // S5-core-P07: the deposit target is exposed via `to`; no calldata.
        Transaction::ValidatorDeposit(_) => "0x".to_string(),
    };
    json!({
        "hash": hash,
        "nonce": quantity(tx.nonce()),
        "blockHash": block_hash.map(str::to_string),
        "blockNumber": entry.map(|e| quantity(e.height)),
        "transactionIndex": entry.map(|e| quantity(u64::from(e.index))),
        "from": tx.sender(),
        "to": tx.receiver(),
        "value": quantity(tx.value()),
        "gas": quantity(match tx {
            Transaction::Transfer(_) => 21_000,
            Transaction::Create(create) => create.gas_limit,
            Transaction::Call(call) => call.gas_limit,
            Transaction::Sealed(sealed) => sealed.open.gas_limit,
            Transaction::Reveal(reveal) => reveal.open.gas_limit,
            Transaction::ValidatorDeposit(_) => 0,
        }),
        "gasPrice": quantity(tx.fee()),
        "input": input,
        "type": if tx.is_sealed() || tx.is_reveal() {
            "0x7e"
        } else {
            "0x0"
        },
        "v": v,
        "r": r,
        "s": s,
    })
}

/// Serialize a block. Fields Strangecoin does not persist are `null`.
pub fn block_json(block: &Block, full_txs: bool, backend: &dyn ChainBackend) -> Value {
    let transactions = if full_txs {
        block
            .transactions
            .iter()
            .map(|tx| transaction_json(None, tx, Some(&block.hash)))
            .collect::<Vec<_>>()
    } else {
        block
            .transactions
            .iter()
            .map(|tx| Value::String(data(&txid(tx))))
            .collect::<Vec<_>>()
    };
    let receipts = backend.tip_receipts();
    let is_tip = backend
        .tip_height()
        .map(|tip| tip == block.index)
        .unwrap_or(false);
    let gas_used = if is_tip {
        Some(quantity(receipts.iter().map(|r| r.gas_used).sum()))
    } else {
        None
    };
    let size = strangecoin_core::serialize::serialize_block(block).len();
    json!({
        "number": quantity(block.index),
        "hash": format!("0x{}", block.hash),
        "parentHash": format!("0x{}", block.previous_hash),
        "nonce": quantity(block.nonce),
        "timestamp": quantity(block.timestamp),
        "stateRoot": data(&block.state_root),
        "transactionsRoot": data(&block.tx_root),
        "receiptsRoot": data(&block.receipts_root),
        "miner": null,
        "difficulty": null,
        "totalDifficulty": null,
        "gasLimit": quantity(BLOCK_GAS_LIMIT),
        "gasUsed": gas_used,
        "logsBloom": null,
        "extraData": "0x",
        "size": quantity(size as u64),
        "uncles": [],
        "transactions": transactions,
    })
}

/// Serialize one receipt, with the tip-only caveat made explicit via `null`s.
pub fn receipt_json(
    receipt: &strangecoin_core::vm::Receipt,
    block_hash: Option<&str>,
    cumulative_gas_before: u64,
    effective_gas_price: u64,
) -> Value {
    let logs = receipt
        .logs
        .iter()
        .enumerate()
        .map(|(index, log)| {
            json!({
                "address": log.address,
                "topics": log.topics.iter().map(|t| data(t)).collect::<Vec<_>>(),
                "data": data(&log.data),
                "blockNumber": quantity(receipt.block_height),
                "transactionHash": data(&receipt.txid),
                "transactionIndex": quantity(u64::from(receipt.tx_index)),
                "logIndex": quantity(index as u64),
                "removed": false,
            })
        })
        .collect::<Vec<_>>();
    json!({
        "transactionHash": data(&receipt.txid),
        "transactionIndex": quantity(u64::from(receipt.tx_index)),
        "blockHash": block_hash.map(str::to_string),
        "blockNumber": quantity(receipt.block_height),
        "from": null,
        "to": null,
        "cumulativeGasUsed": quantity(cumulative_gas_before.saturating_add(receipt.gas_used)),
        "gasUsed": quantity(receipt.gas_used),
        "contractAddress": null,
        "logs": logs,
        "logsBloom": null,
        "status": status_hex(receipt.status),
        "type": "0x0",
        "effectiveGasPrice": quantity(effective_gas_price),
    })
}

/// S5-core-P05: decode an ERC-4337-style `UserOperation` from JSON-RPC params.
/// All fields are required and typed — no silent zero defaults (honesty).
pub fn decode_user_op_params(value: &Value) -> RpcResult<strangecoin_core::aa::UserOperation> {
    use strangecoin_core::aa::{UserGasLimits, UserOperation};

    let object = value
        .as_object()
        .ok_or_else(|| RpcError::InvalidParams("userOp must be an object".into()))?;
    let field = |name: &str| {
        object
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::InvalidParams(format!("missing {name}")))
    };
    Ok(UserOperation {
        sender: field("sender")?.to_string(),
        nonce: decode_quantity("nonce", field("nonce")?)?,
        init_code: decode_hex("initCode", field("initCode")?)?,
        call_data: decode_hex("callData", field("callData")?)?,
        gas_limits: UserGasLimits {
            validation: decode_quantity("validationGasLimit", field("validationGasLimit")?)?,
            execution: decode_quantity("executionGasLimit", field("executionGasLimit")?)?,
        },
        max_fee_per_gas: decode_quantity("maxFeePerGas", field("maxFeePerGas")?)?,
        max_priority_fee_per_gas: decode_quantity(
            "maxPriorityFeePerGas",
            field("maxPriorityFeePerGas")?,
        )?,
        paymaster_and_data: decode_hex("paymasterAndData", field("paymasterAndData")?)?,
        signature: decode_hex("signature", field("signature")?)?,
    })
}

/// S5-core-P05: canonical JSON view of a pending UserOperation.
pub fn user_op_json(hash: &[u8; 32], op: &strangecoin_core::aa::UserOperation) -> Value {
    json!({
        "hash": data(hash),
        "sender": op.sender,
        "nonce": quantity(op.nonce),
        "initCode": data(&op.init_code),
        "callData": data(&op.call_data),
        "validationGasLimit": quantity(op.gas_limits.validation),
        "executionGasLimit": quantity(op.gas_limits.execution),
        "maxFeePerGas": quantity(op.max_fee_per_gas),
        "maxPriorityFeePerGas": quantity(op.max_priority_fee_per_gas),
        "paymasterAndData": data(&op.paymaster_and_data),
        "signature": data(&op.signature),
    })
}

/// Dispatch one `eth_*` method.
pub fn dispatch(
    method: &str,
    params: Option<&Value>,
    backend: &dyn ChainBackend,
) -> RpcResult<Value> {
    let args = params_array(params)?;
    match method {
        "eth_chainId" => Ok(Value::String(quantity(u64::from(backend.chain_id())))),
        "eth_blockNumber" => Ok(Value::String(
            backend
                .tip_height()
                .map(quantity)
                .unwrap_or_else(|| "0x0".to_string()),
        )),
        "eth_gasPrice" => Ok(Value::String(quantity(gas_price(backend)))),
        "eth_maxPriorityFeePerGas" => Ok(Value::String(quantity(suggested_tip(backend)))),
        "eth_feeHistory" => {
            let count = decode_quantity("blockCount", as_str(required(&args, 0, "blockCount")?, "blockCount")?)?;
            let _newest = as_str(required(&args, 1, "newestBlock")?, "newestBlock")?;
            let percentiles: Vec<u64> = required(&args, 2, "rewardPercentiles")?
                .as_array()
                .ok_or_else(|| RpcError::InvalidParams("rewardPercentiles must be an array".into()))?
                .iter()
                .map(|value| {
                    value
                        .as_u64()
                        .ok_or_else(|| RpcError::InvalidParams("percentile must be an integer".into()))
                })
                .collect::<RpcResult<_>>()?;
            Ok(fee_history(backend, count, &percentiles))
        }
        "eth_getBalance" => {
            let address = as_str(required(&args, 0, "address")?, "address")?;
            let tag = args
                .get(1)
                .and_then(Value::as_str)
                .unwrap_or("latest");
            if !matches!(tag, "latest" | "pending") {
                return Err(RpcError::Unsupported(format!(
                    "historical balance at `{tag}` requires an indexer (S4-core-P07)"
                )));
            }
            Ok(Value::String(quantity(backend.get_balance(address))))
        }
        "eth_getTransactionCount" => {
            let address = as_str(required(&args, 0, "address")?, "address")?;
            Ok(Value::String(quantity(backend.get_nonce(address))))
        }
        "eth_getBlockByNumber" => {
            let tag = as_str(required(&args, 0, "blockNumber")?, "blockNumber")?;
            let full = args.get(1).and_then(Value::as_bool).unwrap_or(false);
            let height = resolve_height(tag, backend)?;
            Ok(height
                .and_then(|h| backend.block_by_height(h))
                .map(|b| block_json(&b, full, backend))
                .unwrap_or(Value::Null))
        }
        "eth_getBlockByHash" => {
            let hash = as_str(required(&args, 0, "blockHash")?, "blockHash")?;
            let full = args.get(1).and_then(Value::as_bool).unwrap_or(false);
            Ok(backend
                .block_by_hash(hash)
                .map(|b| block_json(&b, full, backend))
                .unwrap_or(Value::Null))
        }
        "eth_getTransactionByHash" => {
            let id = hash32("txHash", as_str(required(&args, 0, "txHash")?, "txHash")?)?;
            if let Some(entry) = backend.confirmed_tx(&id) {
                let hash = backend
                    .block_by_height(entry.height)
                    .map(|b| b.hash);
                return Ok(transaction_json(Some(&entry), &entry.tx, hash.as_deref()));
            }
            Ok(backend
                .pending_tx(&id)
                .map(|tx| transaction_json(None, &tx, None))
                .unwrap_or(Value::Null))
        }
        "eth_getTransactionReceipt" => {
            let id = hash32("txHash", as_str(required(&args, 0, "txHash")?, "txHash")?)?;
            // ADR-0024 has no receipts CF: receipts are derived and only
            // held for the current tip. Older/pending txs honestly report
            // `null` (documented in docs/spec/rpc_api.md).
            let Some(receipt) = backend.tip_receipt(&id) else {
                return Ok(Value::Null);
            };
            let block_hash = backend
                .block_by_height(receipt.block_height)
                .map(|b| b.hash);
            let before = backend
                .tip_receipts()
                .into_iter()
                .take(receipt.tx_index as usize)
                .map(|r| r.gas_used)
                .sum();
            Ok(receipt_json(&receipt, block_hash.as_deref(), before, gas_price(backend)))
        }
        "eth_getLogs" => {
            let filter = required(&args, 0, "filter")?.clone();
            let object = filter
                .as_object()
                .ok_or_else(|| RpcError::InvalidParams("filter must be an object".into()))?;
            let tip = backend.tip_height().unwrap_or(0);
            let from = object
                .get("fromBlock")
                .and_then(Value::as_str)
                .map(|s| resolve_height(s, backend))
                .transpose()?
                .flatten()
                .unwrap_or(tip);
            let to = object
                .get("toBlock")
                .and_then(Value::as_str)
                .map(|s| resolve_height(s, backend))
                .transpose()?
                .flatten()
                .unwrap_or(tip);
            let addresses = object.get("address").map(|v| match v {
                Value::String(s) => vec![s.clone()],
                Value::Array(values) => values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
                _ => Vec::new(),
            });
            let topics = object.get("topics").and_then(Value::as_array).cloned();
            let block_hash = backend.block_by_height(tip).map(|b| b.hash);
            let mut logs = Vec::new();
            // Tip-only by ADR-0024; an explicit historical range is rejected
            // rather than silently returning an incomplete answer.
            if from > tip || to < tip || from > to {
                return Ok(Value::Array(Vec::new()));
            }
            let mut index = 0u64;
            for receipt in backend.tip_receipts() {
                let height = receipt.block_height;
                let hash = data(&receipt.txid);
                for log in &receipt.logs {
                    let address_ok = addresses
                        .as_ref()
                        .map(|list| list.iter().any(|a| a == &log.address))
                        .unwrap_or(true);
                    let topics_ok = topics.as_ref().map(|wanted| {
                        wanted.iter().enumerate().all(|(i, expected)| match expected {
                            Value::Null => true,
                            Value::String(s) => log
                                .topics
                                .get(i)
                                .map(|t| data(t) == *s)
                                .unwrap_or(false),
                            Value::Array(options) => {
                                let any = options.iter().filter_map(Value::as_str).any(|s| {
                                    log.topics.get(i).map(|t| data(t) == s).unwrap_or(false)
                                });
                                any
                            }
                            _ => false,
                        })
                    }).unwrap_or(true);
                    if address_ok && topics_ok {
                        logs.push(json!({
                            "address": log.address,
                            "topics": log.topics.iter().map(|t| data(t)).collect::<Vec<_>>(),
                            "data": data(&log.data),
                            "blockNumber": quantity(height),
                            "blockHash": block_hash.as_ref().map(|h| format!("0x{h}")),
                            "transactionHash": hash,
                            "transactionIndex": quantity(u64::from(receipt.tx_index)),
                            "logIndex": quantity(index),
                            "removed": false,
                        }));
                    }
                    index += 1;
                }
            }
            Ok(Value::Array(logs))
        }
        "eth_call" => {
            let call = required(&args, 0, "call")?
                .as_object()
                .ok_or_else(|| RpcError::InvalidParams("call must be an object".into()))?;
            let tag = args.get(1).and_then(Value::as_str).unwrap_or("latest");
            if !matches!(tag, "latest" | "pending") {
                return Err(RpcError::Unsupported(format!(
                    "historical eth_call at `{tag}` requires a state archive (S4-core-P07)"
                )));
            }
            let address = call
                .get("to")
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::InvalidParams("call.to must be a string".into()))?;
            let calldata = call
                .get("data")
                .or_else(|| call.get("input"))
                .and_then(Value::as_str)
                .map(|s| decode_hex("calldata", s))
                .transpose()?
                .unwrap_or_default();
            let gas = call
                .get("gas")
                .and_then(Value::as_str)
                .map(|s| decode_quantity("gas", s))
                .transpose()?
                .unwrap_or(BLOCK_GAS_LIMIT);
            let result = backend.call(address, calldata, gas)?;
            Ok(Value::String(data(&result.return_data)))
        }
        "eth_getCode" => {
            let address = as_str(required(&args, 0, "address")?, "address")?;
            Ok(Value::String(
                data(&backend.get_code(address).unwrap_or_default()),
            ))
        }
        "eth_getStorageAt" => {
            let address = as_str(required(&args, 0, "address")?, "address")?;
            let slot = hash32("slot", as_str(required(&args, 1, "slot")?, "slot")?)?;
            Ok(backend
                .get_storage_at(address, &slot)
                .map(|value| data(&value))
                .map_or(Value::Null, Value::String))
        }
        "eth_sendRawTransaction" => {
            let raw = as_str(required(&args, 0, "signedTransaction")?, "signedTransaction")?;
            let bytes = decode_hex("signedTransaction", raw)?;
            if bytes.is_empty() || bytes.len() > crate::MAX_RAW_TX_BYTES {
                return Err(RpcError::InvalidTransaction(format!(
                    "signed tx must be 1..={} bytes",
                    crate::MAX_RAW_TX_BYTES
                )));
            }
            let tx = deserialize_transaction_signed(&bytes)
                .map_err(|err| RpcError::InvalidTransaction(format!("cannot decode signed tx: {err}")))?;
            let id = backend.submit_tx(tx)?;
            Ok(Value::String(data(&id)))
        }
        "eth_sendTransaction" => Err(RpcError::SigningNotSupported(
            "the node never stores wallet keys — sign offline and submit via eth_sendRawTransaction (SDK/CLI)".into(),
        )),
        "eth_sendUserOperation" => {
            let op = decode_user_op_params(required(&args, 0, "userOp")?)?;
            let hash = backend
                .submit_user_op(op)
                .map_err(|err| RpcError::TransactionRejected(err.to_string()))?;
            Ok(Value::String(data(&hash)))
        }
        "eth_getUserOperationByHash" => {
            let hash = hash32("userOpHash", as_str(required(&args, 0, "userOpHash")?, "userOpHash")?)?;
            Ok(backend
                .user_op_by_hash(&hash)
                .map(|op| user_op_json(&hash, &op))
                .unwrap_or(Value::Null))
        }
        "eth_getUserOperationReceipt" => {
            let hash = hash32("userOpHash", as_str(required(&args, 0, "userOpHash")?, "userOpHash")?)?;
            let Some(receipt) = backend.user_op_receipt(&hash) else {
                return Ok(Value::Null);
            };
            Ok(receipt_json(&receipt, None, 0, 0))
        }
        other => Err(RpcError::MethodNotFound(format!("unknown eth method `{other}`"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_and_hashes_are_canonical() {
        assert_eq!(quantity(0), "0x0");
        assert_eq!(quantity(255), "0xff");
        assert_eq!(data(&[0xab, 0x01]), "0xab01");
        assert_eq!(decode_quantity("n", "0x000f").unwrap(), 15);
        assert!(decode_quantity("n", "0x").is_err());
        assert!(hash32("h", "0x00").is_err());
    }

    /// BF-S5-002 golden vector: a full block is `"1.0000"` (not `"0.10000"`).
    #[test]
    fn fee_history_gas_used_ratio_golden_on_full_block() {
        use crate::backend::MockChainBackend;
        use strangecoin_core::economics::fee_market::TRANSFER_GAS_COST;
        use strangecoin_core::types::CallTx;

        let mut txs: Vec<Transaction> = (0..47)
            .map(|i| Transaction::transfer("a", "b", 1, i, 3))
            .collect();
        let remainder = BLOCK_GAS_LIMIT - 47 * TRANSFER_GAS_COST; // 13_000
        txs.push(Transaction::Call(CallTx {
            from: "a".into(),
            to: "b".into(),
            data: Vec::new(),
            value: 0,
            gas_limit: remainder,
            max_fee_per_gas: 10,
            max_priority_fee_per_gas: 1,
            nonce: 47,
            chain_id: 3,
            signature: Vec::new(),
        }));
        let full = Block {
            scip_signals: 0,
            base_fee_per_gas: 10,
            index: 0,
            timestamp: 1,
            transactions: txs,
            previous_hash: "0".repeat(64),
            hash: format!("{:064x}", 0),
            nonce: 0,
            target: "ff".repeat(32),
            consensus_version: 1,
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        let partial = Block {
            index: 1,
            timestamp: 2,
            transactions: vec![Transaction::transfer("a", "b", 1, 0, 3)],
            previous_hash: full.hash.clone(),
            hash: format!("{:064x}", 1),
            nonce: 1,
            ..full.clone()
        };
        let mut backend = MockChainBackend::default();
        backend.chain = vec![full, partial];
        let history = fee_history(&backend, 2, &[50]);
        assert_eq!(
            history["gasUsedRatio"],
            json!(["1.0000", "0.0210"]),
            "full block must be 1.0000 (BF-S5-002)"
        );
        assert_eq!(
            serde_json::to_string(&history).unwrap(),
            serde_json::to_string(&fee_history(&backend, 2, &[50])).unwrap(),
            "fee history must be deterministic"
        );
    }

    /// BF-S5-003: an absent height produces a zero row instead of `continue`,
    /// keeping `baseFeePerGas` / `gasUsedRatio` / `reward` parallel to
    /// `[oldestBlock..=newest]`.
    #[test]
    fn fee_history_missing_height_is_zero_padded() {
        use crate::backend::MockChainBackend;

        let base = Block {
            scip_signals: 0,
            base_fee_per_gas: 512,
            index: 0,
            timestamp: 1,
            transactions: vec![Transaction::transfer("a", "b", 1, 0, 3)],
            previous_hash: "0".repeat(64),
            hash: format!("{:064x}", 0),
            nonce: 0,
            target: "ff".repeat(32),
            consensus_version: 1,
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        let with_index = |index: u64| Block {
            index,
            timestamp: 1 + index,
            previous_hash: format!("{:064x}", index - 1),
            hash: format!("{:064x}", index),
            nonce: index,
            ..base.clone()
        };
        let mut backend = MockChainBackend::default();
        // Height 1 is deliberately absent.
        backend.chain = vec![base.clone(), with_index(2), with_index(3)];
        let history = fee_history(&backend, 4, &[50, 75]);
        assert_eq!(history["oldestBlock"], json!("0x0"));
        let bases = history["baseFeePerGas"].as_array().expect("base fees");
        let ratios = history["gasUsedRatio"].as_array().expect("ratios");
        let rewards = history["reward"].as_array().expect("rewards");
        assert_eq!(bases.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(ratios.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(rewards.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(bases[1], json!("0x0"), "absent height base fee is zero");
        assert_eq!(ratios[1], json!("0.0000"), "absent height ratio is 0.0000");
        assert_eq!(rewards[1], json!(["0x0", "0x0"]), "absent rewards are zero");
        assert_eq!(bases[0], json!("0x200"), "height 0 row is intact");
        assert_eq!(bases[2], json!("0x200"), "height 2 after the gap is intact");
        assert_eq!(
            serde_json::to_string(&history).unwrap(),
            serde_json::to_string(&fee_history(&backend, 4, &[50, 75])).unwrap(),
            "fee history must be deterministic"
        );
    }
}
