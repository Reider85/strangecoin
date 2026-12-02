//! `ChainBackend` implementation for [`BlockchainFacade`] (S4-core-P01).
//!
//! Same strangler split as `mcp_backend.rs`: the API crate owns the JSON-RPC
//! protocol shell; this module supplies chain reads, signed-tx relay, the
//! shared read-only VM path and EventBus-derived subscription events. No
//! consensus rule is touched here.

use strangecoin_api::backend::{BackendError, ChainBackend, ChainEvent, ConfirmedTx};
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
        let raw = self
            .storage_engine()
            .get(Cf::Blocks, &block_by_height_key(height))
            .ok()
            .flatten()?;
        strangecoin_core::serialize::deserialize_block(&raw).ok()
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
        tokio::spawn(async move {
            while let Some(event) = source.recv().await {
                let converted = match event {
                    NodeEvent::BlockApplied { height, hash } => {
                        Some(ChainEvent::NewHead { height, hash })
                    }
                    NodeEvent::TxAccepted { txid: id } => {
                        decode_txid(&id).map(|id| ChainEvent::PendingTransaction { txid: id })
                    }
                    _ => None,
                };
                if let Some(event) = converted {
                    if tx.send(event.clone()).await.is_err() {
                        return;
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
