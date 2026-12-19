//! S5-core-P06: `faucet fund-paymaster` (ADR-0032 §2).
//!
//! Testnet/regtest-only ops path: the faucet's dedicated hot wallet submits a
//! value-bearing `Transaction::Call` to the paymaster contract so an agent's
//! deposit is **on-chain** state. No node keys, no node `config.toml`, no
//! fabricated txid, and no wall clock / RNG on this path.

use serde::Serialize;
use strangecoin_core::aa::paymaster_deposit_selector;
use strangecoin_core::address::decode_address;
use strangecoin_core::vm::BLOCK_GAS_LIMIT;

use super::config::{validate_paymaster_address, FaucetConfig};
use super::error::FaucetError;
use super::hot_wallet::HotWallet;
use super::ledger::Ledger;

/// Bounded VM budget for one `PaymasterContract.deposit` frame (well below the
/// block gas limit, same order as `VALIDATE_USER_OP_GAS_LIMIT`).
pub const PAYMASTER_DEPOSIT_GAS_LIMIT: u64 = 100_000;

/// Maximum address bytes accepted by `paymaster_wat()` (`$deposit` cap).
pub const MAX_AGENT_ADDRESS_LEN: usize = 80;

/// One JSONL record per successful deposit — consumed by ops tooling without
/// scraping logs. `txid` is the real `eth_sendRawTransaction` result.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PaymasterFunding {
    pub agent: String,
    pub paymaster: String,
    pub amount: u64,
    pub txid: String,
}

pub struct PaymasterFundingOptions<'a> {
    pub config: &'a FaucetConfig,
    pub wallet: &'a HotWallet,
    pub ledger: &'a Ledger,
    pub agent: &'a str,
    pub paymaster: &'a str,
    pub amount: u64,
}

/// Canonical `deposit(address, pubkey)` calldata for
/// `crates/strangecoin-vm-wasm/examples/aa_contracts.rs::paymaster_wat()`:
///
/// ```text
/// selector(4) || u32 LE addr_len || agent address || compressed pubkey(33)
/// ```
///
/// The WAT reads the length with `i32.load` at offset 4 (WebAssembly loads are
/// little-endian) and requires `calldata.len() == 8 + addr_len + 33`. This is
/// the same convention as `strangecoin_core::escrow::encode_deposit`; the
/// prompt's "u32 BE" wording is an FBP recorded in `docs/spec/faucet.md` §6.
pub fn encode_paymaster_deposit_data(agent: &str) -> Result<Vec<u8>, FaucetError> {
    let (public, _) = decode_address(agent)?;
    let address = agent.as_bytes();
    if address.is_empty() || address.len() > MAX_AGENT_ADDRESS_LEN {
        return Err(FaucetError::Paymaster(format!(
            "agent address length {} is outside 1..={MAX_AGENT_ADDRESS_LEN}",
            address.len()
        )));
    }
    let pubkey = public.serialize();
    debug_assert_eq!(pubkey.len(), 33);
    let mut out = Vec::with_capacity(4 + 4 + address.len() + pubkey.len());
    out.extend_from_slice(&paymaster_deposit_selector());
    out.extend_from_slice(&(address.len() as u32).to_le_bytes());
    out.extend_from_slice(address);
    out.extend_from_slice(&pubkey);
    Ok(out)
}

/// Submit one on-chain deposit. All consensus-relevant checks are fail-closed
/// before signing: config (mainnet/unknown chain), node chain id, agent HRP,
/// paymaster shape, amount and balance floor.
pub async fn fund_paymaster(
    options: PaymasterFundingOptions<'_>,
) -> Result<PaymasterFunding, FaucetError> {
    let PaymasterFundingOptions {
        config,
        wallet,
        ledger,
        agent,
        paymaster,
        amount,
    } = options;
    config.validate()?;
    validate_paymaster_address(paymaster)?;
    if amount == 0 {
        return Err(FaucetError::Config(
            "paymaster deposit amount must be positive".into(),
        ));
    }
    if PAYMASTER_DEPOSIT_GAS_LIMIT == 0 || PAYMASTER_DEPOSIT_GAS_LIMIT > BLOCK_GAS_LIMIT {
        return Err(FaucetError::Paymaster(
            "deposit gas limit is outside the block gas budget".into(),
        ));
    }
    let node_chain = ledger.chain_id().await?;
    if node_chain != config.chain_id || node_chain != wallet.chain_id() {
        return Err(FaucetError::ChainMismatch {
            expected: config.chain_id,
            actual: node_chain,
        });
    }
    let (_, agent_chain) = decode_address(agent)?;
    if agent_chain != node_chain {
        return Err(FaucetError::InvalidAddress(format!(
            "agent chain {agent_chain} != faucet chain {node_chain}"
        )));
    }
    wallet.assert_funds(ledger).await?;
    let data = encode_paymaster_deposit_data(agent)?;
    let nonce = ledger.nonce(&wallet.address()?).await?.saturating_add(1);
    let txid = wallet
        .call_with_nonce(
            ledger,
            paymaster,
            data,
            amount,
            PAYMASTER_DEPOSIT_GAS_LIMIT,
            nonce,
        )
        .await?;
    Ok(PaymasterFunding {
        agent: agent.to_string(),
        paymaster: paymaster.to_string(),
        amount,
        txid,
    })
}
