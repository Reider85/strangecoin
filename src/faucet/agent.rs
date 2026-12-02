//! S4-core-P06: `faucet fund-agent --count N` (AI-P05 interface).
//!
//! Agent identities come from a dedicated agent mnemonic via the ADR-0028 HD
//! paths (`m/44'/1234'/SHA256(agent_id)'/0/...`). Each funded agent gets its
//! own keystore under `--agents-dir`; stdout is JSONL so `cargo strangecoin
//! agent devnet` can consume addresses and txids without scraping logs.

use std::path::{Path, PathBuf};

use serde::Serialize;
use strangecoin_wallet::{
    derive_secret_key, encode_address, DerivationPath, HdKeystore, Language, Mnemonic,
};

use super::config::FaucetConfig;
use super::error::FaucetError;
use super::hot_wallet::{keystore_address, HotWallet};
use super::ledger::Ledger;

pub const MAX_AGENTS: usize = 1000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AgentFunding {
    pub index: usize,
    pub agent_id: String,
    pub address: String,
    pub txid: String,
    pub keystore: PathBuf,
}

pub fn agent_root_path(index: usize) -> Result<DerivationPath, FaucetError> {
    let agent_id = format!("agent-{index}");
    DerivationPath::agent_root(&agent_id)
        .map_err(|err| FaucetError::Agent(format!("bad agent path: {err}")))
}

pub fn agent_address(
    mnemonic: &Mnemonic,
    index: usize,
    chain_id: u32,
) -> Result<String, FaucetError> {
    let seed = mnemonic.to_seed("");
    let secret = derive_secret_key(&seed, &agent_root_path(index)?)
        .map_err(|err| FaucetError::Agent(format!("agent key derivation failed: {err}")))?;
    encode_address(&secret, chain_id).map_err(FaucetError::Wallet)
}

pub struct AgentFundingOptions<'a> {
    pub config: &'a FaucetConfig,
    pub wallet: &'a HotWallet,
    pub ledger: &'a Ledger,
    pub password: &'a str,
    pub agent_mnemonic_phrase: &'a str,
    pub count: usize,
    pub agents_dir: &'a Path,
    pub amount: u64,
}

pub async fn fund_agents(
    options: AgentFundingOptions<'_>,
) -> Result<Vec<AgentFunding>, FaucetError> {
    let AgentFundingOptions {
        config,
        wallet,
        ledger,
        password,
        agent_mnemonic_phrase,
        count,
        agents_dir,
        amount,
    } = options;
    if count == 0 || count > MAX_AGENTS {
        return Err(FaucetError::Agent(format!(
            "count must be 1..={MAX_AGENTS}"
        )));
    }
    let node_chain = ledger.chain_id().await?;
    if node_chain != config.chain_id || node_chain != wallet.chain_id() {
        return Err(FaucetError::ChainMismatch {
            expected: config.chain_id,
            actual: node_chain,
        });
    }
    wallet.assert_funds(ledger).await?;
    let base_nonce = ledger.nonce(&wallet.address()?).await?.saturating_add(1);
    let mnemonic = Mnemonic::from_phrase(agent_mnemonic_phrase, Language::English)?;
    let mut funding = Vec::with_capacity(count);
    for index in 0..count {
        let agent_id = format!("agent-{index}");
        let path = agent_root_path(index)?;
        let address = agent_address(&mnemonic, index, node_chain)?;
        let keystore = HdKeystore::new(&mnemonic, "", password, agents_dir, &path.to_string())?;
        let keystore_path = HdKeystore::path_for(agents_dir, &keystore.file().public_key)?;
        let stored_address = keystore_address(&keystore, node_chain)?;
        if stored_address != address {
            return Err(FaucetError::Agent(format!(
                "agent {agent_id} keystore address differs from derived address"
            )));
        }
        let nonce = base_nonce
            .checked_add(index as u64)
            .ok_or_else(|| FaucetError::Agent("nonce overflow in agent batch".into()))?;
        let txid = wallet
            .fund_with_nonce(ledger, &address, amount, nonce)
            .await?;
        funding.push(AgentFunding {
            index,
            agent_id,
            address,
            txid,
            keystore: keystore_path,
        });
    }
    Ok(funding)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devnet_core::{DEVNET_ONLY_MNEMONIC, DEVNET_PREFUND_AMOUNT};
    use crate::test_support::TestDir;

    #[test]
    fn agent_paths_and_addresses_are_deterministic() {
        let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English).unwrap();
        let first = agent_address(&mnemonic, 0, 3).unwrap();
        assert_eq!(first, agent_address(&mnemonic, 0, 3).unwrap());
        assert_ne!(first, agent_address(&mnemonic, 1, 3).unwrap());
        assert_eq!(agent_root_path(0).unwrap(), agent_root_path(0).unwrap());
        assert_ne!(agent_root_path(0).unwrap(), agent_root_path(1).unwrap());
    }

    #[tokio::test]
    async fn fund_agents_is_fail_closed_and_emits_jsonl_records() {
        let dir = TestDir::new("faucet_fund_agents");
        let config = FaucetConfig {
            state_path: dir.path().join("state"),
            keystore_path: dir.path().join("hot.json"),
            ..Default::default()
        };
        let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        let ledger = Ledger::mock(3);
        ledger
            .as_mock()
            .unwrap()
            .set_balance(&wallet.address().unwrap(), 100_000);
        let agents_dir = dir.path().join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();

        let wrong_ledger = Ledger::mock(1);
        let wrong = fund_agents(AgentFundingOptions {
            config: &config,
            wallet: &wallet,
            ledger: &wrong_ledger,
            password: "pass",
            agent_mnemonic_phrase: DEVNET_ONLY_MNEMONIC,
            count: 2,
            agents_dir: &agents_dir,
            amount: DEVNET_PREFUND_AMOUNT,
        })
        .await;
        assert!(matches!(wrong, Err(FaucetError::ChainMismatch { .. })));

        let funded = fund_agents(AgentFundingOptions {
            config: &config,
            wallet: &wallet,
            ledger: &ledger,
            password: "pass",
            agent_mnemonic_phrase: DEVNET_ONLY_MNEMONIC,
            count: 3,
            agents_dir: &agents_dir,
            amount: DEVNET_PREFUND_AMOUNT,
        })
        .await
        .unwrap();
        assert_eq!(funded.len(), 3);
        assert_eq!(funded[0].index, 0);
        assert_eq!(funded[2].agent_id, "agent-2");
        assert_eq!(ledger.as_mock().unwrap().submitted().len(), 3);
        let json = serde_json::to_string(&funded[0]).unwrap();
        assert!(json.contains("\"agent_id\":\"agent-0\""));
        assert!(json.contains("\"address\""));
        assert!(json.contains("\"txid\""));
    }
}
