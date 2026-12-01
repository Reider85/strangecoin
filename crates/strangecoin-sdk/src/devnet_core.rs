use std::path::Path;

use strangecoin::test_support::craft_block_at;
use strangecoin::BlockchainFacade;
use strangecoin_core::abi::{AbiParam, AbiValue};
use strangecoin_core::vm::TxStatus;
use strangecoin_core::Transaction;
use strangecoin_wallet::{DerivationPath, Language, Mnemonic, Signer};

use crate::error::{Result, SdkError};
use crate::wallet::InMemorySigner;

pub const DEVNET_CHAIN_ID: u32 = 3;
pub const DEVNET_ONLY_MNEMONIC: &str =
    "test test test test test test test test test test test junk";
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
    timestamp: u64,
}

impl Devnet {
    pub fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let facade = BlockchainFacade::open_local(dir.path(), DEVNET_CHAIN_ID);
        let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English)?;
        let seed = mnemonic.to_seed("");
        let path = DerivationPath::bip44(0, 0, 0)?;
        let secret = strangecoin_wallet::derive_secret_key(&seed, &path)?;
        let signer = InMemorySigner::new(secret, DEVNET_CHAIN_ID)?;
        let granted = facade.grant_initial_balance_to_first_wallet(signer.address())?;
        if !granted {
            return Err(SdkError::Other("devnet grant was rejected".into()));
        }
        Ok(Self {
            _dir: dir,
            facade,
            signer,
            timestamp: 1,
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

    pub fn advance(&mut self, blocks: u64) {
        for _ in 0..blocks {
            craft_block_at(&self.facade, Vec::new(), self.timestamp);
            self.timestamp += 1;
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
        craft_block_at(&self.facade, vec![tx], self.timestamp);
        self.timestamp += 1;
        Ok(strangecoin_core::address::derive_contract_address(
            self.signer.address(),
            nonce,
            DEVNET_CHAIN_ID,
        )?)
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
