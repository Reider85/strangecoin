//! `McpBackend` impl for [`BlockchainFacade`] (AI-P02, ADR-0029).
//!
//! Same strangler split as `strangecoin_net::BlockchainView`: the MCP crate
//! owns the protocol shell, this module wires it to the monolith — chain
//! lookups, mempool admission, the read-only VM path and event derivation.
//! Gate 3 of prompt-stage3.md §8.3 (business logic stays out of pure-core;
//! no consensus rules touched).

use strangecoin_core::aa::{
    paymaster_address, quota_window, sponsor_policy_allowed, sponsor_quota_allowed,
};
use strangecoin_core::serialize::{deserialize_block, txid};
use strangecoin_core::types::{Block, BlockHeader, Transaction};
use strangecoin_core::vm::TxStatus;
use strangecoin_core::UserOperation;
use strangecoin_mcp::{
    tools::estimate_fee::fee_quote, CallOutcome, ContractInfo, McpBackend, McpError, McpEvent,
    PaymasterInfoView, PaymasterQuoteView, TxRecord, UserOpStatusView,
};

use crate::events::NodeEvent;
use crate::storage::{block_by_height_key, Cf};
use crate::BlockchainFacade;

impl McpBackend for BlockchainFacade {
    fn tip_header(&self) -> Option<BlockHeader> {
        self.tip().map(|block| block.header())
    }

    fn block_by_height(&self, height: u64) -> Option<Block> {
        // S3-P09 O(1) point-get: Blocks CF is keyed by BE height (ADR-0024).
        if let Ok(Some(raw)) = self
            .storage_engine()
            .get(Cf::Blocks, &block_by_height_key(height))
        {
            if let Ok(block) = deserialize_block(&raw) {
                return Some(block);
            }
        }
        // S5-mcp-P01: same in-memory fallback as `ChainBackend` (S5-core-P03) —
        // freshly crafted/devnet blocks may not be flushed to the CF yet, and
        // `fee_history`/`estimate_fee` must not fabricate an empty chain.
        self.chain_snapshot()
            .into_iter()
            .find(|block| block.index == height)
    }

    fn block_by_hash(&self, hash_hex: &str) -> Option<Block> {
        BlockchainFacade::block_by_hash(self, hash_hex)
    }

    fn get_balance(&self, address: &str) -> u64 {
        BlockchainFacade::get_balance(self, address)
    }

    fn get_nonce(&self, address: &str) -> u64 {
        BlockchainFacade::get_nonce(self, address)
    }

    fn pending_balance(&self, address: &str) -> u64 {
        // Spec §2.2: confirmed adjusted by the mempool. The formula lives on
        // the facade (BF-S4-P07) so the agent API reports the same figure.
        BlockchainFacade::pending_balance(self, address)
    }

    fn submit_tx(&self, tx: Transaction) -> Result<[u8; 32], McpError> {
        let id = txid(&tx);
        self.apply_tx(tx)
            .map_err(|err| McpError::Rejected(err.to_string()))?;
        Ok(id)
    }

    fn call_contract(
        &self,
        address: &str,
        calldata: Vec<u8>,
        gas_limit: u64,
    ) -> Result<CallOutcome, McpError> {
        // UI-P03: the wallet's `eth_call` seam and this MCP tool share one
        // read-only execution path (src/blockchain/read_only.rs).
        let result = super::read_only::read_only_call(self, address, calldata, gas_limit).map_err(
            |err| match err {
                super::read_only::ReadOnlyError::NotFound(msg) => McpError::NotFound(msg),
                super::read_only::ReadOnlyError::Rejected(msg) => McpError::Rejected(msg),
            },
        )?;
        Ok(CallOutcome {
            gas_used: result.gas_used,
            return_data: result.return_data,
            logs: result.logs,
            status: result.status,
        })
    }

    fn get_tx_with_receipt(&self, txid_hex: &str) -> Result<TxRecord, McpError> {
        let bytes = hex::decode(txid_hex.strip_prefix("0x").unwrap_or(txid_hex))
            .map_err(|err| McpError::InvalidParams(format!("bad txid hex: {err}")))?;
        let id: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| McpError::InvalidParams("txid must be 32 bytes (64 hex chars)".into()))?;

        let tx = self
            .get_tx(&id)
            .ok_or_else(|| McpError::NotFound(format!("tx `{txid_hex}` not found")))?;
        let location = self.tx_location(&id);
        let height = location.map(|(height, _)| height);

        // Receipts are derived and only held for the tip block (ADR-0024 has
        // no receipts CF); older txs report `receipt: null` with the
        // confirmed `height` (documented in the spec amendment).
        let receipt = match (height, self.tip().map(|tip| tip.index)) {
            (Some(h), Some(tip)) if h == tip => {
                self.tip_receipts().into_iter().find(|r| r.txid == id)
            }
            _ => None,
        };

        Ok(TxRecord {
            tx,
            receipt,
            height,
        })
    }

    fn contract_info(&self, address: &str) -> Result<ContractInfo, McpError> {
        let account = self
            .get_account(address)
            .ok_or_else(|| McpError::NotFound(format!("no account `{address}`")))?;
        let contract = account
            .as_contract()
            .ok_or_else(|| McpError::NotFound(format!("`{address}` is not a contract account")))?;
        Ok(ContractInfo {
            code: self.with_inner(|bc| bc.codes.get(address).cloned()),
            storage_root: Some(contract.storage_root),
            abi_json: None,
        })
    }

    fn subscribe_events(&self) -> tokio::sync::mpsc::Receiver<McpEvent> {
        let (tx, rx) = tokio::sync::mpsc::channel(64);
        let mut source = self.event_bus().subscribe_async(64);
        let facade = self.clone();
        tokio::spawn(async move {
            while let Some(event) = source.recv().await {
                match event {
                    NodeEvent::BlockApplied { height, hash } => {
                        // Fixed order per block (two nodes replaying the same
                        // block emit the same sequence):
                        // BlockApplied → FeeDelta → UserOp(included/rejected)
                        // → TxConfirmed → EventLog.
                        if tx
                            .send(McpEvent::BlockApplied {
                                height,
                                hash: hash.clone(),
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                        let base_before = height
                            .checked_sub(1)
                            .and_then(|parent| facade.block_by_height(parent))
                            .map(|block| block.header().base_fee_per_gas)
                            .unwrap_or(0);
                        let base_after = facade
                            .block_by_height(height)
                            .map(|block| block.header().base_fee_per_gas)
                            .unwrap_or(base_before);
                        let (_, suggested_tip, fee_market_active) = fee_quote(&facade);
                        if tx
                            .send(McpEvent::FeeDelta {
                                height,
                                base_fee_before: base_before,
                                base_fee_after: base_after,
                                suggested_tip,
                                fee_market_active,
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                        // Terminal UserOp states are receipt-derived (tip-only,
                        // no receipts CF — pre-existing ADR-0024 limitation).
                        let mut terminal: Vec<(String, McpEvent)> = Vec::new();
                        if let Some(block) = facade.block_by_height(height) {
                            for transaction in &block.transactions {
                                if let Transaction::Call(call) = transaction {
                                    if call.to == "0x08" {
                                        if let Ok(ops) =
                                            strangecoin_core::aa::decode_bundle(&call.data)
                                        {
                                            let txid_hex = hex::encode(txid(transaction));
                                            let status = facade
                                                .tip_receipts()
                                                .into_iter()
                                                .find(|r| hex::encode(r.txid) == txid_hex)
                                                .map(|r| r.status);
                                            for op in ops {
                                                let hash = hex::encode(op.hash());
                                                // `bundled` is observed from the
                                                // committed EntryPoint bundle.
                                                terminal.push((
                                                    format!("{hash}:0"),
                                                    McpEvent::UserOpLifecycle {
                                                        height,
                                                        hash: hash.clone(),
                                                        state: "bundled".into(),
                                                        sender: None,
                                                        nonce: None,
                                                        reason: None,
                                                    },
                                                ));
                                                let state = match status {
                                                    Some(TxStatus::Success) => "included",
                                                    Some(_) => "rejected",
                                                    None => continue,
                                                };
                                                terminal.push((
                                                    format!("{hash}:1"),
                                                    McpEvent::UserOpLifecycle {
                                                        height,
                                                        hash,
                                                        state: state.into(),
                                                        sender: None,
                                                        nonce: None,
                                                        reason: None,
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        terminal.sort_by(|left, right| left.0.cmp(&right.0));
                        for (_, entry) in terminal {
                            if tx.send(entry).await.is_err() {
                                return;
                            }
                        }
                        if let Some(block) = facade.block_by_height(height) {
                            for transaction in &block.transactions {
                                if transaction.is_coinbase() {
                                    continue;
                                }
                                let confirmed = McpEvent::TxConfirmed {
                                    txid: hex::encode(txid(transaction)),
                                    height,
                                };
                                if tx.send(confirmed).await.is_err() {
                                    return;
                                }
                            }
                        }
                        // EventLog needs this block's receipts — available only
                        // while it is still the tip (best-effort, see TxRecord).
                        let is_tip = facade.tip().map(|tip| tip.hash == hash).unwrap_or(false);
                        if is_tip {
                            for receipt in facade.tip_receipts() {
                                for log in &receipt.logs {
                                    let entry = McpEvent::EventLog {
                                        height,
                                        txid: hex::encode(receipt.txid),
                                        address: log.address.clone(),
                                        topics: log.topics.iter().map(hex::encode).collect(),
                                        data: hex::encode(&log.data),
                                    };
                                    if tx.send(entry).await.is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    NodeEvent::UserOpLifecycle {
                        hash_hex,
                        state,
                        height,
                        sender,
                        nonce,
                        reason,
                    } => {
                        if tx
                            .send(McpEvent::UserOpLifecycle {
                                height,
                                hash: hash_hex,
                                state,
                                sender,
                                nonce,
                                reason,
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    #[cfg(feature = "indexer")]
                    NodeEvent::AcpLifecycle {
                        task_hash,
                        state,
                        updated_height,
                        ..
                    } => {
                        let (base_fee, suggested_tip, fee_market_active) = fee_quote(&facade);
                        if tx
                            .send(McpEvent::EscrowFeeContext {
                                height: updated_height,
                                task_hash,
                                state,
                                base_fee,
                                suggested_tip,
                                fee_market_active,
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        });
        rx
    }

    // ---- Stage 5 economy surface (S5-mcp-P01, ADR-0029 amendment 15) ----

    fn user_op_status(&self, hash_hex: &str) -> Result<UserOpStatusView, McpError> {
        let cleaned = hash_hex.strip_prefix("0x").unwrap_or(hash_hex);
        let bytes = hex::decode(cleaned)
            .map_err(|err| McpError::InvalidParams(format!("bad `hash` hex: {err}")))?;
        let hash: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
            McpError::InvalidParams("`hash` must be 32 bytes (64 hex chars)".into())
        })?;
        // Receipt wins over the pool: an included op may still sit in the
        // isolated pool until the bundler sweep. Both reads are honest — the
        // receipt lookup is tip-only (ADR-0024, no receipts CF).
        if let Some(receipt) = self.user_op_receipt(&hash) {
            let state = if receipt.status == strangecoin_core::vm::TxStatus::Success {
                "included"
            } else {
                "rejected"
            };
            return Ok(UserOpStatusView {
                hash,
                state: state.into(),
                height: Some(receipt.block_height),
                sender: None,
                nonce: None,
            });
        }
        if let Some(op) = self.user_op_by_hash(&hash) {
            return Ok(UserOpStatusView {
                hash,
                state: "pooled".into(),
                height: None,
                sender: Some(op.sender),
                nonce: Some(op.nonce),
            });
        }
        Err(McpError::NotFound(format!("userop `{hash_hex}` not found")))
    }

    fn paymaster_info(&self) -> Result<PaymasterInfoView, McpError> {
        let snapshot = self.paymaster_policy().ok_or_else(|| {
            McpError::Unsupported(
                "paymaster policy is not configured (enable [paymaster] and restart)".into(),
            )
        })?;
        let config = snapshot.config;
        Ok(PaymasterInfoView {
            contract: config.contract,
            enabled: config.enabled,
            floor: config.deposit_floor,
            window_blocks: config.quota_window_blocks,
            per_agent_quota: config.per_agent_quota,
            max_gas_per_op: config.max_gas_per_op,
            whitelist: config.whitelist,
            allowed_methods: config.allowed_methods,
            rate_limit_per_minute: config.rate_limit_per_minute,
        })
    }

    fn paymaster_quote(
        &self,
        agent: &str,
        op: &UserOperation,
    ) -> Result<PaymasterQuoteView, McpError> {
        let snapshot = self.paymaster_policy().ok_or_else(|| {
            McpError::Unsupported(
                "paymaster policy is not configured (enable [paymaster] and restart)".into(),
            )
        })?;
        let config = &snapshot.config;
        let contract = paymaster_address(op).unwrap_or_else(|| config.contract.clone());
        let deposit = self.paymaster_deposit(&contract, agent);
        let height = self.tip().map(|block| block.index).unwrap_or(0);
        let window = quota_window(height, config.quota_window_blocks);
        let quota_used = snapshot
            .quota
            .used(agent, height, config.quota_window_blocks)
            .map_err(McpError::Unsupported)?;
        let method: [u8; 4] = op
            .call_data
            .get(..4)
            .and_then(|bytes| bytes.try_into().ok())
            .unwrap_or([0; 4]);
        let gas = op.gas_limits.total();
        let allowed = parse_allowed_methods(&config.allowed_methods);
        // No mutation here: `try_consume` belongs to the real sponsor path.
        let verdict = if deposit < config.deposit_floor || deposit < gas {
            "insufficient_deposit"
        } else if sponsor_policy_allowed(
            &config.whitelist,
            &allowed,
            &method,
            gas,
            config.max_gas_per_op,
            agent,
        )
        .is_err()
        {
            "policy_denied"
        } else if sponsor_quota_allowed(quota_used, config.per_agent_quota, window).is_err() {
            "quota_exhausted"
        } else {
            "ok"
        };
        Ok(PaymasterQuoteView {
            contract,
            agent: agent.to_string(),
            deposit,
            floor: config.deposit_floor,
            quota_used,
            quota_limit: config.per_agent_quota,
            window,
            max_gas_per_op: config.max_gas_per_op,
            verdict: verdict.into(),
        })
    }

    fn submit_user_op(&self, op: UserOperation) -> Result<[u8; 32], McpError> {
        BlockchainFacade::submit_user_op(self, op)
            .map_err(|err| McpError::Rejected(err.to_string()))
    }
}

/// Hex selector parsing shared with `NodePaymaster::new` (ADR-0032). Invalid
/// entries are skipped — an empty result denies every method (fail-closed).
fn parse_allowed_methods(raw: &[String]) -> Vec<[u8; 4]> {
    raw.iter()
        .filter_map(|selector| {
            let digits = selector.strip_prefix("0x").unwrap_or(selector);
            if digits.len() != 8 {
                return None;
            }
            let bytes = hex::decode(digits).ok()?;
            bytes.try_into().ok()
        })
        .collect()
}
