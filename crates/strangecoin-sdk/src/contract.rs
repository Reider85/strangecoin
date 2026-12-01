use strangecoin_core::abi::{encode_args, AbiDocument, AbiParam, AbiValue};
use strangecoin_core::Transaction;
use strangecoin_wallet::Signer;

use crate::abi::{decode_output, encode_calldata};
use crate::error::Result;
use crate::rpc::RpcClient;

pub const DEFAULT_DERIVATION_PATH: &str = "m/44'/1234'/0'/0/0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployResult {
    pub txid: [u8; 32],
    pub contract_address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub address: String,
    pub local_hash: [u8; 32],
    pub onchain_hash: [u8; 32],
    pub matched: bool,
}

pub struct ContractFactory<'a> {
    client: &'a RpcClient,
    chain_id: u32,
}

impl<'a> ContractFactory<'a> {
    pub fn new(client: &'a RpcClient, chain_id: u32) -> Self {
        Self { client, chain_id }
    }

    pub fn encode_constructor(params: &[AbiParam], values: &[AbiValue]) -> Result<Vec<u8>> {
        Ok(encode_args(params, values)?)
    }

    pub fn encode_call(
        document: &AbiDocument,
        function: &str,
        values: &[AbiValue],
    ) -> Result<Vec<u8>> {
        encode_calldata(document, function, values)
    }

    pub fn decode_call(
        document: &AbiDocument,
        function: &str,
        data: &[u8],
    ) -> Result<Vec<AbiValue>> {
        decode_output(document, function, data)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn deploy<S: Signer>(
        &self,
        signer: &S,
        from: &str,
        code: Vec<u8>,
        init_args: Vec<u8>,
        constructor_params: Vec<AbiParam>,
        endowment: u64,
        gas_limit: u64,
        nonce: u64,
    ) -> Result<DeployResult> {
        let mut tx = Transaction::create_with(
            from,
            code,
            init_args,
            constructor_params,
            endowment,
            gas_limit,
            nonce,
            self.chain_id,
        );
        signer.sign_transaction(&mut tx, DEFAULT_DERIVATION_PATH)?;
        let txid = strangecoin_core::serialize::txid(&tx);
        let raw = format!(
            "0x{}",
            hex::encode(strangecoin_core::serialize::serialize_transaction_signed(
                &tx
            ))
        );
        let returned = self.client.send_raw_transaction(&raw).await?;
        let parsed = returned
            .strip_prefix("0x")
            .and_then(|value| hex::decode(value).ok())
            .unwrap_or_default();
        if parsed != txid {
            return Err(crate::error::SdkError::InvalidResponse(format!(
                "deploy txid mismatch: local {} vs rpc {returned}",
                hex::encode(txid)
            )));
        }
        let contract_address =
            strangecoin_core::address::derive_contract_address(from, nonce, self.chain_id)?;
        Ok(DeployResult {
            txid,
            contract_address,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn call<S: Signer>(
        &self,
        signer: &S,
        from: &str,
        to: &str,
        data: Vec<u8>,
        value: u64,
        gas_limit: u64,
        nonce: u64,
    ) -> Result<[u8; 32]> {
        let mut tx = Transaction::call(from, to, data, value, gas_limit, nonce, self.chain_id);
        signer.sign_transaction(&mut tx, DEFAULT_DERIVATION_PATH)?;
        let txid = strangecoin_core::serialize::txid(&tx);
        let raw = format!(
            "0x{}",
            hex::encode(strangecoin_core::serialize::serialize_transaction_signed(
                &tx
            ))
        );
        self.client.send_raw_transaction(&raw).await?;
        Ok(txid)
    }

    pub async fn verify(&self, address: &str, local_code: &[u8]) -> Result<VerifyReport> {
        let onchain_code = self.client.get_code(address).await?;
        let local_hash = *blake3::hash(local_code).as_bytes();
        let onchain_hash = *blake3::hash(&onchain_code).as_bytes();
        Ok(VerifyReport {
            address: address.to_string(),
            local_hash,
            onchain_hash,
            matched: local_code == onchain_code.as_slice(),
        })
    }
}
