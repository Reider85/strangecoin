//! S4-core-P06: faucet hot wallet — a dedicated HD keystore (separate from
//! node/agent keys). The balance floor stops funding and emits a tracing
//! alert before it is breached, never after.

use std::path::PathBuf;

use strangecoin_core::address::decode_address;
use strangecoin_core::serialize::serialize_transaction_signed;
use strangecoin_core::Transaction;
use strangecoin_wallet::{HdKeystore, Language, Mnemonic};
use tracing::error;

use super::config::FaucetConfig;
use super::error::FaucetError;
use super::ledger::Ledger;

pub struct HotWallet {
    keystore: HdKeystore,
    chain_id: u32,
    derivation_path: String,
    amount: u64,
    min_balance: u64,
}

impl HotWallet {
    pub fn load(config: &FaucetConfig, password: &str) -> Result<(Self, PathBuf), FaucetError> {
        let keystore = HdKeystore::load(password, &config.keystore_path)?;
        Self::from_keystore(keystore, config)
    }

    /// Create a fresh hot-wallet keystore from an operator-supplied mnemonic.
    /// The mnemonic arrives via env/stdin — never config.toml or logs.
    pub fn init(
        config: &FaucetConfig,
        password: &str,
        mnemonic_phrase: &str,
    ) -> Result<(Self, PathBuf), FaucetError> {
        let mnemonic = Mnemonic::from_phrase(mnemonic_phrase, Language::English)?;
        let keystore = HdKeystore::new(
            &mnemonic,
            "",
            password,
            &config.state_path,
            &config.derivation_path,
        )?;
        let path = HdKeystore::path_for(&config.state_path, &keystore.file().public_key)?;
        let (wallet, _) = Self::from_keystore(keystore, config)?;
        Ok((wallet, path))
    }

    fn from_keystore(
        keystore: HdKeystore,
        config: &FaucetConfig,
    ) -> Result<(Self, PathBuf), FaucetError> {
        let address = keystore.address(config.chain_id)?;
        let (_, address_chain) = decode_address(&address)?;
        if address_chain != config.chain_id {
            return Err(FaucetError::Config(format!(
                "hot-wallet address belongs to chain {address_chain}, config says {}",
                config.chain_id
            )));
        }
        let wallet = Self {
            keystore,
            chain_id: config.chain_id,
            derivation_path: config.derivation_path.clone(),
            amount: config.amount_per_request,
            min_balance: config.min_balance,
        };
        Ok((wallet, config.keystore_path.clone()))
    }

    pub fn address(&self) -> Result<String, FaucetError> {
        Ok(self.keystore.address(self.chain_id)?)
    }

    pub fn chain_id(&self) -> u32 {
        self.chain_id
    }

    pub fn amount(&self) -> u64 {
        self.amount
    }

    pub fn min_balance(&self) -> u64 {
        self.min_balance
    }

    pub fn keystore(&self) -> &HdKeystore {
        &self.keystore
    }

    /// Fail closed with a structured alert when the hot wallet is too low.
    pub async fn assert_funds(&self, ledger: &Ledger) -> Result<u64, FaucetError> {
        let balance = ledger.balance(&self.address()?).await?;
        if balance < self.min_balance {
            error!(
                target: "faucet",
                address = %self.address()?,
                balance,
                minimum = self.min_balance,
                "faucet hot-wallet balance below alert threshold; funding stopped"
            );
            return Err(FaucetError::WalletLow {
                balance,
                minimum: self.min_balance,
            });
        }
        Ok(balance)
    }

    pub async fn fund(&self, ledger: &Ledger, to: &str) -> Result<String, FaucetError> {
        self.fund_amount(ledger, to, self.amount).await
    }

    pub async fn fund_amount(
        &self,
        ledger: &Ledger,
        to: &str,
        amount: u64,
    ) -> Result<String, FaucetError> {
        let (_, address_chain) = decode_address(to)?;
        if address_chain != self.chain_id {
            return Err(FaucetError::InvalidAddress(format!(
                "recipient chain {address_chain} != faucet chain {}",
                self.chain_id
            )));
        }
        let from = self.address()?;
        let nonce = ledger.nonce(&from).await?.saturating_add(1);
        self.fund_with_nonce(ledger, to, amount, nonce).await
    }

    /// Same as [`Self::fund_amount`] with an explicit nonce, so an agent batch
    /// can allocate consecutive nonces without a mempool RBF collision.
    pub async fn fund_with_nonce(
        &self,
        ledger: &Ledger,
        to: &str,
        amount: u64,
        nonce: u64,
    ) -> Result<String, FaucetError> {
        self.fund_with_nonce_and_fee(ledger, to, amount, nonce, 0)
            .await
    }

    /// S5-ui-P01: the faucet hot wallet pays the EIP-1559 fee cap so the
    /// recipient receives `amount` without paying gas (`fee_sponsorship`).
    pub async fn fund_with_nonce_and_fee(
        &self,
        ledger: &Ledger,
        to: &str,
        amount: u64,
        nonce: u64,
        max_fee_per_gas: u64,
    ) -> Result<String, FaucetError> {
        let (_, address_chain) = decode_address(to)?;
        if address_chain != self.chain_id {
            return Err(FaucetError::InvalidAddress(format!(
                "recipient chain {address_chain} != faucet chain {}",
                self.chain_id
            )));
        }
        let from = self.address()?;
        let mut transaction = Transaction::transfer(&from, to, amount, nonce, self.chain_id);
        if let Transaction::Transfer(transfer) = &mut transaction {
            transfer.max_fee_per_gas = max_fee_per_gas;
            transfer.max_priority_fee_per_gas = 0;
        }
        self.keystore
            .sign_transaction(&mut transaction, &self.derivation_path)?;
        let raw = format!(
            "0x{}",
            hex::encode(serialize_transaction_signed(&transaction))
        );
        ledger.submit(&raw).await
    }

    pub async fn fund_sponsored(
        &self,
        ledger: &Ledger,
        to: &str,
        gas_price: u64,
    ) -> Result<String, FaucetError> {
        let (_, address_chain) = decode_address(to)?;
        if address_chain != self.chain_id {
            return Err(FaucetError::InvalidAddress(format!(
                "recipient chain {address_chain} != faucet chain {}",
                self.chain_id
            )));
        }
        let from = self.address()?;
        let nonce = ledger.nonce(&from).await?.saturating_add(1);
        self.fund_with_nonce_and_fee(ledger, to, self.amount, nonce, gas_price)
            .await
    }

    /// S5-core-P06 (ADR-0032): sign a value-bearing `Call` with an explicit
    /// nonce — the paymaster deposit path. Same key/derivation and raw-tx
    /// encoding as `fund_with_nonce`; never touches node keys.
    pub async fn call_with_nonce(
        &self,
        ledger: &Ledger,
        to: &str,
        data: Vec<u8>,
        value: u64,
        gas_limit: u64,
        nonce: u64,
    ) -> Result<String, FaucetError> {
        if gas_limit == 0 {
            return Err(FaucetError::Config(
                "call gas_limit must be positive".into(),
            ));
        }
        let from = self.address()?;
        let mut transaction =
            Transaction::call(&from, to, data, value, gas_limit, nonce, self.chain_id);
        self.keystore
            .sign_transaction(&mut transaction, &self.derivation_path)?;
        let raw = format!(
            "0x{}",
            hex::encode(serialize_transaction_signed(&transaction))
        );
        ledger.submit(&raw).await
    }
}

pub fn keystore_address(keystore: &HdKeystore, chain_id: u32) -> Result<String, FaucetError> {
    Ok(keystore.address(chain_id)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devnet_core::{DEVNET_ONLY_MNEMONIC, DEVNET_PREFUND_AMOUNT};
    use crate::test_support::TestDir;

    fn config(dir: &TestDir) -> FaucetConfig {
        FaucetConfig {
            state_path: dir.path().join("state"),
            keystore_path: dir.path().join("hot.json"),
            amount_per_request: DEVNET_PREFUND_AMOUNT,
            min_balance: 5000,
            ..Default::default()
        }
    }

    #[test]
    fn hot_wallet_init_is_regtest_only_and_deterministic() {
        let dir = TestDir::new("faucet_wallet_init");
        let config = config(&dir);
        let (first, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        let (second, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        assert_eq!(first.address().unwrap(), second.address().unwrap());
        assert_eq!(decode_address(&first.address().unwrap()).unwrap().1, 3);
        assert_eq!(first.amount(), DEVNET_PREFUND_AMOUNT);
    }

    #[tokio::test]
    async fn low_balance_fails_closed_before_any_submit() {
        let dir = TestDir::new("faucet_wallet_low");
        let config = config(&dir);
        let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        let ledger = Ledger::mock(3);
        let error = wallet.assert_funds(&ledger).await.unwrap_err();
        assert!(matches!(error, FaucetError::WalletLow { .. }));
        assert!(ledger.as_mock().unwrap().submitted().is_empty());
    }

    #[tokio::test]
    async fn funded_wallet_submits_a_signed_transfer() {
        let dir = TestDir::new("faucet_wallet_fund");
        let config = config(&dir);
        let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        let ledger = Ledger::mock(3);
        ledger
            .as_mock()
            .unwrap()
            .set_balance(&wallet.address().unwrap(), 100_000);
        wallet.assert_funds(&ledger).await.unwrap();
        let recipient = crate::devnet_core::dev_account_address(1).unwrap();
        let txid = wallet.fund(&ledger, &recipient).await.unwrap();
        assert!(txid.starts_with("0x"));
        assert_eq!(ledger.as_mock().unwrap().submitted().len(), 1);
        assert!(matches!(
            wallet.fund(&ledger, "not-an-address").await,
            Err(FaucetError::Core(_))
        ));
    }
}
