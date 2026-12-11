//! S4-core-P03/P04: in-process devnet library (`cargo strangecoin test`,
//! agent devnet in AI-P05). P04 moved the deterministic primitives into the
//! node crate so the CLI and the SDK share one implementation; this module
//! keeps the public `Devnet`/`DevnetRun` surface and adds 10-account
//! pre-funding, instant mining and snapshot-fork support.

use std::path::Path;

pub use strangecoin::devnet_core::{
    dev_account_address, dev_account_addresses, dev_account_secret, devnet_timestamp, mine_instant,
    prefund_devnet, DEVNET_CHAIN_ID, DEVNET_MINE_MAX_BLOCKS, DEVNET_PREFUND_ACCOUNTS,
    DEVNET_PREFUND_AMOUNT, DEVNET_TIMESTAMP_DELTA_SECS,
};
use strangecoin::test_support::craft_block_at;
use strangecoin::BlockchainFacade;
use strangecoin_core::abi::{AbiParam, AbiValue};
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Block;
use strangecoin_core::vm::TxStatus;
use strangecoin_core::Transaction;
use strangecoin_wallet::{Language, Mnemonic, Signer};

use crate::error::{Result, SdkError};
use crate::wallet::InMemorySigner;

pub const DEVNET_ONLY_MNEMONIC: &str = strangecoin::devnet_core::DEVNET_ONLY_MNEMONIC;
pub const DEVNET_GAS_LIMIT: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevnetRun {
    pub contract_address: String,
    pub return_data: Vec<u8>,
    pub gas_used: u64,
    pub success: bool,
}

pub struct Devnet {
    _dir: tempfile::TempDir,
    facade: BlockchainFacade,
    signer: InMemorySigner,
}

impl Devnet {
    /// Fresh regtest devnet: 10 deterministic accounts × 1000 SC each.
    pub fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let facade = BlockchainFacade::open_local(dir.path(), DEVNET_CHAIN_ID);
        // Validate the hard-coded DEV mnemonic even though the shared helper
        // derives the addresses (fail early on a corrupted phrase).
        Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English).map_err(SdkError::Wallet)?;
        let signer = InMemorySigner::new(dev_account_secret(0)?, DEVNET_CHAIN_ID)?;
        facade
            .set_devnet_enabled(true)
            .map_err(|err| SdkError::Other(err.to_string()))?;
        prefund_devnet(&facade).map_err(|err| SdkError::Other(err.to_string()))?;
        Ok(Self {
            _dir: dir,
            facade,
            signer,
        })
    }

    /// AI-P05: fund an agent address directly from the deterministic dev
    /// account in a crafted block (no faucet process, no wall clock/RNG).
    /// The returned txid is the canonical on-chain transfer id.
    pub fn fund_agent(&mut self, address: &str, amount: u64) -> Result<[u8; 32]> {
        self.fund_agent_from(0, address, amount)
    }

    /// Same deterministic transfer from a specific DEV account (0..9).
    /// Each account holds `DEVNET_PREFUND_AMOUNT`, so at most one full-size
    /// funding per account — the CLI agent devnet rotates through them.
    pub fn fund_agent_from(
        &mut self,
        dev_index: u32,
        address: &str,
        amount: u64,
    ) -> Result<[u8; 32]> {
        if dev_index as usize >= DEVNET_PREFUND_ACCOUNTS {
            return Err(SdkError::Other(format!(
                "dev account index {dev_index} outside 0..{DEVNET_PREFUND_ACCOUNTS}"
            )));
        }
        let signer = InMemorySigner::new(dev_account_secret(dev_index)?, DEVNET_CHAIN_ID)?;
        let source = signer.address().to_string();
        let nonce = self.facade.get_nonce(&source);
        let mut tx = Transaction::transfer(&source, address, amount, nonce, DEVNET_CHAIN_ID);
        signer.sign_transaction(&mut tx, crate::contract::DEFAULT_DERIVATION_PATH)?;
        let transaction_id = txid(&tx);
        craft_block_at(&self.facade, vec![tx], self.next_timestamp());
        Ok(transaction_id)
    }

    /// Fork from a regtest snapshot (ADR-0026 commitment-verified import).
    /// Honest naming: this is never a mainnet fork.
    pub fn fork_from_snapshot(snapshot: &Path) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        strangecoin::devnet_core::fork_from_snapshot(snapshot, dir.path())
            .map_err(|err| SdkError::Other(err.to_string()))?;
        let facade = BlockchainFacade::open_local(dir.path(), DEVNET_CHAIN_ID);
        facade
            .set_devnet_enabled(true)
            .map_err(|err| SdkError::Other(err.to_string()))?;
        let signer = InMemorySigner::new(dev_account_secret(0)?, DEVNET_CHAIN_ID)?;
        Ok(Self {
            _dir: dir,
            facade,
            signer,
        })
    }

    pub fn facade(&self) -> &BlockchainFacade {
        &self.facade
    }

    pub fn signer(&self) -> &InMemorySigner {
        &self.signer
    }

    pub fn funded_address(&self) -> &str {
        self.signer.address()
    }

    pub fn chain_id(&self) -> u32 {
        DEVNET_CHAIN_ID
    }

    pub fn tip_height(&self) -> u64 {
        self.facade.tip().map(|block| block.index).unwrap_or(0)
    }

    fn next_timestamp(&self) -> u64 {
        devnet_timestamp(self.tip_height() + 1)
    }

    /// Instantly craft `blocks` empty blocks at height-derived timestamps.
    pub fn mine(&mut self, blocks: u64) -> Result<Vec<Block>> {
        mine_instant(&self.facade, blocks).map_err(|err| SdkError::Other(err.to_string()))
    }

    pub fn advance(&mut self, blocks: u64) {
        for _ in 0..blocks {
            craft_block_at(&self.facade, Vec::new(), self.next_timestamp());
        }
    }

    pub fn deploy_wat(&mut self, wat: &str) -> Result<String> {
        let nonce = self.facade.get_nonce(self.signer.address());
        let mut tx = Transaction::create(
            self.signer.address(),
            wat.as_bytes().to_vec(),
            Vec::new(),
            0,
            nonce,
            DEVNET_CHAIN_ID,
        );
        self.signer
            .sign_transaction(&mut tx, crate::contract::DEFAULT_DERIVATION_PATH)?;
        craft_block_at(&self.facade, vec![tx], self.next_timestamp());
        Ok(strangecoin_core::address::derive_contract_address(
            self.signer.address(),
            nonce,
            DEVNET_CHAIN_ID,
        )?)
    }

    /// BF-S4-P05: submit one signed `Call` in a crafted block on the
    /// in-process devnet. The batched-tx cookbook encodes three `BatchEntry`
    /// values with `strangecoin_core::batch` and forwards them through this
    /// single outer call — the same authorization shape as the node's
    /// `agent_signAndSubmitBatch` (one signature, derived per-entry txids).
    pub fn submit_call(&mut self, to: &str, data: Vec<u8>, value: u64) -> Result<[u8; 32]> {
        let from = self.signer.address().to_string();
        let nonce = self.facade.get_nonce(&from);
        let mut tx = Transaction::call(
            &from,
            to,
            data,
            value,
            DEVNET_GAS_LIMIT,
            nonce,
            DEVNET_CHAIN_ID,
        );
        self.signer
            .sign_transaction(&mut tx, crate::contract::DEFAULT_DERIVATION_PATH)?;
        let transaction_id = txid(&tx);
        craft_block_at(&self.facade, vec![tx], self.next_timestamp());
        Ok(transaction_id)
    }

    pub fn call(
        &self,
        address: &str,
        calldata: Vec<u8>,
    ) -> Result<strangecoin_core::vm::ExecutionResult> {
        strangecoin::blockchain::read_only::read_only_call(
            &self.facade,
            address,
            calldata,
            DEVNET_GAS_LIMIT,
        )
        .map_err(|error| SdkError::ReadOnly(format!("{error:?}")))
    }

    pub fn run(&mut self, wat: &str, calldata: Vec<u8>) -> Result<DevnetRun> {
        let contract_address = self.deploy_wat(wat)?;
        let result = self.call(&contract_address, calldata)?;
        Ok(DevnetRun {
            contract_address,
            return_data: result.return_data,
            gas_used: result.gas_used,
            success: result.status == TxStatus::Success,
        })
    }

    pub fn constructor_args(params: &[AbiParam], values: &[AbiValue]) -> Result<Vec<u8>> {
        crate::contract::ContractFactory::encode_constructor(params, values)
    }

    pub fn source_path(&self) -> &Path {
        self._dir.path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fund_agent_uses_the_dev_account_balance() {
        let mut devnet = Devnet::new().unwrap();
        let source = devnet.funded_address().to_string();
        assert_eq!(devnet.facade().get_balance(&source), DEVNET_PREFUND_AMOUNT);
        let recipient = dev_account_address(1).unwrap();
        devnet.fund_agent(&recipient, 10).unwrap();
        assert_eq!(
            devnet.facade().get_balance(&recipient),
            DEVNET_PREFUND_AMOUNT + 10
        );
    }
}
