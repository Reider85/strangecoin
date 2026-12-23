//! `ChainBackend` implementation for [`BlockchainFacade`] (S4-core-P01).
//!
//! Same strangler split as `mcp_backend.rs`: the API crate owns the JSON-RPC
//! protocol shell; this module supplies chain reads, signed-tx relay, the
//! shared read-only VM path and EventBus-derived subscription events. No
//! consensus rule is touched here.

use strangecoin_api::backend::{
    BackendError, ChainBackend, ChainEvent, ConfirmedTx, EmissionInfo, PaymasterPolicyView,
    ScipStatus, SealedStatus, ValidatorDepositView, ValidatorSetInfo,
};
use strangecoin_core::consensus::{u256_div, u256_from_u64, u256_mul_sat};
use strangecoin_core::economics::emission::{
    block_reward_at_height_with_gate, TAIL_RATE_DENOMINATOR, TAIL_RATE_NUMERATOR,
};
use strangecoin_core::governance::{
    evaluate_window, window_bounds, window_index_for, SCIP_MAX_ID, SCIP_SUPPORT_DEN,
    SCIP_SUPPORT_NUM, SCIP_WINDOW_BLOCKS,
};
use strangecoin_core::serialize::{deserialize_transaction_signed, txid};
use strangecoin_core::state::witness::StateWitness;
use strangecoin_core::types::{AccountState, Block, Transaction};
use strangecoin_core::vm::{ExecutionResult, Receipt};
use tokio::sync::mpsc;

use crate::events::NodeEvent;
use crate::storage::{block_by_height_key, decode_mempool_key, Cf};
use crate::BlockchainFacade;

impl ChainBackend for BlockchainFacade {
    fn chain_id(&self) -> u32 {
        BlockchainFacade::chain_id(self)
    }

    fn tip_height(&self) -> Option<u64> {
        self.chain_info().map(|info| info.tip_height)
    }

    fn block_by_height(&self, height: u64) -> Option<Block> {
        // S3-P09 O(1) point-get: Blocks CF keyed by big-endian height.
        if let Ok(Some(raw)) = self
            .storage_engine()
            .get(Cf::Blocks, &block_by_height_key(height))
        {
            if let Ok(block) = strangecoin_core::serialize::deserialize_block(&raw) {
                return Some(block);
            }
        }
        // S5-core-P03: a freshly committed chain may not have been flushed to
        // the CF yet (devnet/craft paths). The in-memory chain is the live
        // authoritative view; fall back to it instead of reporting a missing
        // header and fabricating a zero fee estimate.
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

    fn get_account(&self, address: &str) -> Option<AccountState> {
        BlockchainFacade::get_account(self, address)
    }

    fn get_code(&self, address: &str) -> Option<Vec<u8>> {
        self.with_inner(|bc| bc.codes.get(address).cloned())
    }

    fn get_storage_at(&self, address: &str, slot: &[u8; 32]) -> Option<[u8; 32]> {
        let snapshot = self.state_snapshot();
        let value = snapshot.contract_storage().get(address)?.get(slot)?;
        if value.len() > 32 {
            return None;
        }
        let mut word = [0u8; 32];
        word[32 - value.len()..].copy_from_slice(value);
        Some(word)
    }

    fn confirmed_tx(&self, id: &[u8; 32]) -> Option<ConfirmedTx> {
        let (height, index) = self.tx_location(id)?;
        let tx = self.get_tx(id)?;
        Some(ConfirmedTx { tx, height, index })
    }

    fn pending_tx(&self, id: &[u8; 32]) -> Option<Transaction> {
        self.mempool_tx(id)
    }

    fn tip_receipt(&self, id: &[u8; 32]) -> Option<Receipt> {
        let (height, _) = self.tx_location(id)?;
        let tip = self.tip_height()?;
        if height != tip {
            return None;
        }
        self.tip_receipts().into_iter().find(|r| r.txid == *id)
    }

    fn tip_receipts(&self) -> Vec<Receipt> {
        BlockchainFacade::tip_receipts(self)
    }

    fn mempool_entries(&self) -> Vec<Transaction> {
        // Both sources are needed: apply_tx mutates the in-memory pool first,
        // and Cf::Mempool is written on save_state (write-behind). Merging by
        // txid and sorting yields one deterministic view from either state.
        let mut entries = Vec::new();
        if let Ok(values) = self.storage_engine().iterate_prefix(Cf::Mempool, b"") {
            for (key, value) in values {
                if decode_mempool_key(&key).is_none() {
                    continue;
                }
                if let Ok(tx) = deserialize_transaction_signed(&value) {
                    entries.push(tx);
                }
            }
        }
        for tx in self.mempool_transactions() {
            if !entries.iter().any(|known| txid(known) == txid(&tx)) {
                entries.push(tx);
            }
        }
        entries.sort_by_key(|tx| (tx.sender().to_string(), tx.nonce(), hex::encode(txid(tx))));
        entries
    }

    fn submit_tx(&self, tx: Transaction) -> Result<[u8; 32], BackendError> {
        let id = txid(&tx);
        self.apply_tx(tx)
            .map_err(|err| BackendError::Rejected(err.to_string()))?;
        Ok(id)
    }

    fn submit_sealed(
        &self,
        sealed: strangecoin_core::types::SealedTx,
    ) -> Result<[u8; 32], BackendError> {
        BlockchainFacade::submit_sealed_transaction(self, sealed).map_err(|err| match err {
            crate::error::StrangecoinError::EncryptedMempoolDisabled => {
                BackendError::Unsupported(err.to_string())
            }
            other => BackendError::Rejected(other.to_string()),
        })
    }

    fn sealed_envelope(&self, id: &[u8; 32]) -> Option<strangecoin_core::types::SealedTx> {
        BlockchainFacade::sealed_envelope(self, id)
    }

    fn sealed_status(&self, sealed_txid: &[u8; 32]) -> Option<SealedStatus> {
        BlockchainFacade::sealed_status(self, sealed_txid).map(|lifecycle| SealedStatus {
            sealed_txid: *sealed_txid,
            state: lifecycle.state,
            sealed_height: lifecycle.sealed_height,
            reveal_height: lifecycle.reveal_height,
            gas_used: lifecycle.gas_used,
        })
    }

    fn submit_user_op(
        &self,
        op: strangecoin_core::aa::UserOperation,
    ) -> Result<[u8; 32], BackendError> {
        BlockchainFacade::submit_user_op(self, op).map_err(|err| match err {
            crate::error::StrangecoinError::AaDisabled
            | crate::error::StrangecoinError::AaNotActive { .. } => {
                BackendError::Unsupported(err.to_string())
            }
            other => BackendError::Rejected(other.to_string()),
        })
    }

    fn user_op_by_hash(&self, hash: &[u8; 32]) -> Option<strangecoin_core::aa::UserOperation> {
        BlockchainFacade::user_op_by_hash(self, hash)
    }

    fn user_op_receipt(&self, hash: &[u8; 32]) -> Option<Receipt> {
        BlockchainFacade::user_op_receipt(self, hash)
    }

    fn user_op_pool_entries(&self) -> Vec<strangecoin_core::aa::UserOperation> {
        BlockchainFacade::user_op_pool_entries(self, 256)
    }

    fn call(
        &self,
        address: &str,
        calldata: Vec<u8>,
        gas_limit: u64,
    ) -> Result<ExecutionResult, BackendError> {
        crate::blockchain::read_only::read_only_call(self, address, calldata, gas_limit).map_err(
            |err| match err {
                crate::blockchain::read_only::ReadOnlyError::NotFound(what) => {
                    BackendError::NotFound(what)
                }
                crate::blockchain::read_only::ReadOnlyError::Rejected(why) => {
                    BackendError::Rejected(why)
                }
            },
        )
    }

    fn witness(&self, height: u64) -> Result<StateWitness, BackendError> {
        self.build_witness_for_block(height)
            .map_err(|err| BackendError::Internal(err.to_string()))
    }

    fn subscribe_events(&self) -> mpsc::Receiver<ChainEvent> {
        let (tx, rx) = mpsc::channel(64);
        let mut source = self.event_bus().subscribe_async(64);
        let facade = self.clone();
        let mut seen_activations: std::collections::BTreeSet<(u32, u64)> = facade
            .scip_registry()
            .activations
            .iter()
            .map(|r| (r.scip_id, r.activation_height))
            .collect();
        tokio::spawn(async move {
            while let Some(event) = source.recv().await {
                let converted = match event {
                    NodeEvent::BlockApplied { height, hash } => {
                        Some(ChainEvent::NewHead { height, hash })
                    }
                    NodeEvent::TxAccepted { txid: id } => {
                        decode_txid(&id).map(|id| ChainEvent::PendingTransaction { txid: id })
                    }
                    // S5-core-P02: the EventBus event is height-only; the
                    // stream consumer dedups by activation height.
                    NodeEvent::TailEmissionActivated { activation_height } => {
                        Some(ChainEvent::TailEmissionActivated { activation_height })
                    }
                    NodeEvent::UserOpLifecycle {
                        hash_hex,
                        state,
                        height,
                        sender,
                        nonce,
                        reason,
                    } => Some(ChainEvent::UserOpLifecycle {
                        hash_hex,
                        state,
                        height,
                        sender,
                        nonce,
                        reason,
                    }),
                    _ => None,
                };
                if let Some(event) = converted {
                    if tx.send(event.clone()).await.is_err() {
                        return;
                    }
                    // S5-core-P01: activation notifications are derived from
                    // the registry after each applied block. `seen` is
                    // height/id-keyed and monotone — no clock, no duplicates.
                    for record in facade.scip_registry().activations {
                        let key = (record.scip_id, record.activation_height);
                        if seen_activations.insert(key) {
                            let activation = ChainEvent::ScipActivated {
                                scip_id: record.scip_id,
                                activation_height: record.activation_height,
                            };
                            if tx.send(activation).await.is_err() {
                                return;
                            }
                        }
                    }
                    // Logs are derived only while the block is still the tip
                    // (ADR-0024 has no receipts CF).
                    if let ChainEvent::NewHead { height, .. } = &event {
                        let is_tip = facade.tip_height() == Some(*height);
                        if is_tip {
                            for receipt in facade.tip_receipts() {
                                if receipt.logs.is_empty() {
                                    continue;
                                }
                                let logs = ChainEvent::Logs {
                                    height: *height,
                                    txid: receipt.txid,
                                    logs: receipt.logs.clone(),
                                };
                                if tx.send(logs).await.is_err() {
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        });
        rx
    }

    fn gas_price(&self) -> u64 {
        // Fixed until Stage 5 fee market (EIP-1559 analogue); invariant #20.
        0
    }

    fn scip_status(&self, scip_id: u32) -> Option<ScipStatus> {
        if scip_id == 0 || scip_id > SCIP_MAX_ID {
            return None;
        }
        let tip = self.tip_height().unwrap_or(0);
        let index = window_index_for(tip);
        let (start_height, end_height) = window_bounds(index);
        let headers = self.headers_from_height(start_height, SCIP_WINDOW_BLOCKS as usize);
        let tally = evaluate_window(&headers, scip_id);
        let support_bps =
            if tally.total_work == [0; 4] || headers.len() as u64 != SCIP_WINDOW_BLOCKS {
                0
            } else {
                u256_div(
                    u256_mul_sat(tally.support_work, u256_from_u64(10_000)),
                    tally.total_work,
                )[0]
                .min(10_000)
            };
        let record = self
            .scip_registry()
            .activations
            .into_iter()
            .find(|r| r.scip_id == scip_id);
        Some(ScipStatus {
            scip_id,
            window_index: index,
            start_height,
            end_height,
            support_work: tally.support_work,
            total_work: tally.total_work,
            support_bps,
            threshold_bps: (SCIP_SUPPORT_NUM as u64 * 10_000) / SCIP_SUPPORT_DEN as u64,
            activated: record.is_some(),
            activation_height: record.map(|r| r.activation_height),
            consensus_version: record.map(|r| r.consensus_version),
        })
    }

    fn emission_info(&self, height: u64) -> Option<EmissionInfo> {
        // S5-core-P02 (ADR-0038): the registry is authoritative for the
        // activation height; reward is the same pure function used by the
        // validator, so the forecast cannot diverge from consensus.
        let registry = self.scip_registry();
        let activation_height = registry
            .record_for(crate::governance::SCIP_TAIL_EMISSION)
            .map(|record| record.activation_height);
        let tail_active = activation_height.is_some_and(|at| height >= at);
        let total_supply = BlockchainFacade::total_supply(self);
        Some(EmissionInfo {
            height,
            phase: if tail_active { "tail" } else { "initial" },
            activation_height,
            block_reward: block_reward_at_height_with_gate(
                height,
                total_supply,
                BlockchainFacade::chain_id(self),
                tail_active,
            ),
            tail_rate_num: TAIL_RATE_NUMERATOR,
            tail_rate_den: TAIL_RATE_DENOMINATOR,
            total_supply,
        })
    }

    fn validator_set(&self) -> Option<ValidatorSetInfo> {
        // S5-core-P07 (ADR-0042): PoS is NOT active — report the real recorded
        // deposits but never claim a live validator set.
        const SCIP_STAKING: u32 = 7;
        let registry = self.scip_registry();
        let record = registry.record_for(SCIP_STAKING);
        Some(ValidatorSetInfo {
            pos_active: false,
            scip_id: SCIP_STAKING,
            activated: record.is_some(),
            activation_height: record.map(|r| r.activation_height),
            validators: BlockchainFacade::validator_set(self)
                .into_iter()
                .map(|deposit| ValidatorDepositView {
                    validator: deposit.validator,
                    amount: deposit.amount,
                })
                .collect(),
        })
    }

    fn validator_deposit(&self, validator: &str) -> Option<ValidatorDepositView> {
        let amount = BlockchainFacade::validator_deposit(self, validator);
        (amount > 0).then(|| ValidatorDepositView {
            validator: validator.to_string(),
            amount,
        })
    }

    fn paymaster_policy(&self, agent: Option<&str>) -> Option<PaymasterPolicyView> {
        let snapshot = BlockchainFacade::paymaster_policy(self)?;
        let config = snapshot.config;
        let height = self.tip_height().unwrap_or(0);
        let (agent_deposit, quota_used) = match agent {
            Some(address) => {
                let deposit = BlockchainFacade::paymaster_deposit(self, &config.contract, address);
                let used = snapshot
                    .quota
                    .used(address, height, config.quota_window_blocks)
                    .ok();
                (Some(deposit), used)
            }
            None => (None, None),
        };
        Some(PaymasterPolicyView {
            contract: config.contract,
            enabled: config.enabled,
            deposit_floor: config.deposit_floor,
            quota_window_blocks: config.quota_window_blocks,
            per_agent_quota: config.per_agent_quota,
            max_gas_per_op: config.max_gas_per_op,
            rate_limit_per_minute: config.rate_limit_per_minute,
            agent: agent.map(str::to_string),
            agent_deposit,
            quota_used,
        })
    }

    fn devnet_mine(&self, blocks: u64) -> Result<Vec<Block>, BackendError> {
        crate::devnet_core::mine_instant(self, blocks).map_err(|err| match err {
            crate::error::StrangecoinError::ConfigError(_)
            | crate::error::StrangecoinError::GrantBlocksDisabled => {
                // An ordinary node never opts in — report honestly instead of
                // silently crafting blocks for a non-devnet chain.
                BackendError::Unsupported(err.to_string())
            }
            _ => BackendError::Internal(err.to_string()),
        })
    }
}

fn decode_txid(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(hex.strip_prefix("0x").unwrap_or(hex)).ok()?;
    bytes.as_slice().try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_txid_is_strict() {
        assert!(decode_txid(&"11".repeat(32)).is_some());
        assert!(decode_txid("0x00").is_none());
        assert!(decode_txid("zz").is_none());
    }
}
