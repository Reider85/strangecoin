//! `AgentBackend` implementation for [`BlockchainFacade`] (AI-P06).
//!
//! Same strangler split as `rpc_backend.rs`: the API crate owns the
//! protocol/method layer, this adapter supplies chain reads, signed-tx relay,
//! confirmation state and a discarded VM simulation frame. No consensus rule
//! is touched, and no value is fabricated when data is unavailable.

use strangecoin_api::backend::{
    AgentBackend, BackendError, FeeQuote, SimOutcome, TxConfirmation, TxRecord,
};
use strangecoin_core::economics::fee_market::{
    effective_gas_price, nearest_rank_percentile, FEE_MARKET_CONSENSUS_VERSION,
};
use strangecoin_core::serialize::txid;
use strangecoin_core::vm::TxStatus;

use crate::blockchain::read_only;
use crate::BlockchainFacade;

impl AgentBackend for BlockchainFacade {
    fn get_balance(&self, address: &str) -> u64 {
        BlockchainFacade::get_balance(self, address)
    }

    fn pending_balance(&self, address: &str) -> std::result::Result<u64, BackendError> {
        Ok(BlockchainFacade::pending_balance(self, address))
    }

    fn get_nonce(&self, address: &str) -> u64 {
        BlockchainFacade::get_nonce(self, address)
    }

    fn next_nonce(&self, address: &str) -> u64 {
        let pending = self
            .mempool_transactions()
            .iter()
            .filter(|tx| tx.sender() == address)
            .count() as u64;
        self.get_nonce(address)
            .saturating_add(pending)
            .saturating_add(1)
    }

    fn chain_id(&self) -> u32 {
        BlockchainFacade::chain_id(self)
    }

    fn tip_height(&self) -> u64 {
        self.tip().map(|block| block.index).unwrap_or(0)
    }

    fn current_fee(&self) -> Option<FeeQuote> {
        let tip = self.tip()?;
        let active = tip.consensus_version >= FEE_MARKET_CONSENSUS_VERSION;
        let base_fee = tip.base_fee_per_gas;
        let mut tips: Vec<u64> = tip
            .transactions
            .iter()
            .filter(|tx| !tx.is_coinbase())
            .map(|tx| effective_gas_price(tx, base_fee).saturating_sub(base_fee))
            .collect();
        tips.sort_unstable();
        Some(FeeQuote {
            base_fee_per_gas: base_fee,
            suggested_tip_per_gas: nearest_rank_percentile(&tips, 50),
            active,
        })
    }

    fn submit_tx(
        &self,
        tx: strangecoin_core::types::Transaction,
    ) -> Result<[u8; 32], BackendError> {
        let id = txid(&tx);
        self.apply_tx(tx)
            .map_err(|err| BackendError::Rejected(err.to_string()))?;
        Ok(id)
    }

    fn submit_user_op(
        &self,
        op: strangecoin_core::UserOperation,
    ) -> Result<[u8; 32], BackendError> {
        BlockchainFacade::submit_user_op(self, op)
            .map_err(|err| BackendError::Rejected(err.to_string()))
    }

    fn tx_confirmation(&self, txid_hex: &str) -> Result<TxConfirmation, BackendError> {
        let raw = txid_hex.strip_prefix("0x").unwrap_or(txid_hex);
        let bytes =
            hex::decode(raw).map_err(|_| BackendError::NotFound(format!("invalid txid: {raw}")))?;
        let id: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| BackendError::NotFound(format!("invalid txid: {raw}")))?;
        if let Some((height, _)) = self.tx_location(&id) {
            return Ok(TxConfirmation::Confirmed { height });
        }
        if self.mempool_tx(&id).is_some() {
            return Ok(TxConfirmation::Mempool);
        }
        Err(BackendError::NotFound(format!("unknown txid {txid_hex}")))
    }

    fn simulate_call(
        &self,
        from: &str,
        to: &str,
        data: Vec<u8>,
        value: u64,
        gas_limit: u64,
    ) -> Result<SimOutcome, BackendError> {
        let result =
            read_only::simulate_call(self, from, to, data, value, gas_limit).map_err(|err| {
                match err {
                    read_only::ReadOnlyError::NotFound(what) => BackendError::NotFound(what),
                    read_only::ReadOnlyError::Rejected(why) => BackendError::Rejected(why),
                }
            })?;
        Ok(SimOutcome {
            gas_used: result.gas_used,
            success: result.status == TxStatus::Success,
        })
    }

    fn txs_involving(&self, address: &str, max_blocks: u64) -> Vec<TxRecord> {
        let Some(tip) = self.tip() else {
            return Vec::new();
        };
        let first = tip
            .index
            .saturating_sub(max_blocks.saturating_sub(1).max(1))
            .max(1);
        let mut rows = Vec::new();
        for height in first..=tip.index {
            let Some(block) = strangecoin_api::backend::ChainBackend::block_by_height(self, height)
            else {
                continue;
            };
            for tx in block.transactions {
                if tx.sender() != address && tx.receiver() != Some(address) {
                    continue;
                }
                rows.push(TxRecord {
                    txid: hex::encode(txid(&tx)),
                    height,
                    timestamp: block.timestamp,
                    tx,
                });
            }
        }
        rows.sort_by(|a, b| b.height.cmp(&a.height).then_with(|| a.txid.cmp(&b.txid)));
        rows
    }
}
