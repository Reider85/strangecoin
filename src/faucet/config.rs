//! S4-core-P06: standalone faucet configuration (ops service only — not part
//! of the node's `Config`, never stores secrets). All secrets are read from
//! environment variables named by the `*_env` keys.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::error::FaucetError;
use super::http::parse_loopback_http_url;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8548";
pub const DEFAULT_RPC_HTTP: &str = "127.0.0.1:8545";
pub const DEFAULT_CHAIN_ID: u32 = 3;
pub const DEFAULT_AMOUNT: u64 = 1000;
pub const DEFAULT_MIN_BALANCE: u64 = 10_000;
pub const DEFAULT_DERIVATION_PATH: &str = "m/44'/1234'/0'/0/0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FaucetConfig {
    pub listen_addr: String,
    pub rpc_http: String,
    pub chain_id: u32,
    pub state_path: PathBuf,
    pub keystore_path: PathBuf,
    pub derivation_path: String,
    pub amount_per_request: u64,
    pub min_balance: u64,
    pub requests_per_ip_per_day: u64,
    pub requests_per_address_per_day: u64,
    pub captcha_required: bool,
    pub captcha_verification_url: String,
    pub captcha_secret_env: String,
    pub password_env: String,
    pub mnemonic_env: String,
    pub agent_mnemonic_env: String,
    pub agent_keystore_dir: PathBuf,
    pub allowed_origins: Vec<String>,
}

impl Default for FaucetConfig {
    fn default() -> Self {
        Self {
            listen_addr: DEFAULT_LISTEN.into(),
            rpc_http: DEFAULT_RPC_HTTP.into(),
            chain_id: DEFAULT_CHAIN_ID,
            state_path: PathBuf::from("./data/faucet"),
            keystore_path: PathBuf::new(),
            derivation_path: DEFAULT_DERIVATION_PATH.into(),
            amount_per_request: DEFAULT_AMOUNT,
            min_balance: DEFAULT_MIN_BALANCE,
            requests_per_ip_per_day: 1,
            requests_per_address_per_day: 1,
            captcha_required: false,
            captcha_verification_url: "http://127.0.0.1:1/verify".into(),
            captcha_secret_env: "STRANGECOIN_FAUCET_CAPTCHA_SECRET".into(),
            password_env: "STRANGECOIN_FAUCET_PASSWORD".into(),
            mnemonic_env: "STRANGECOIN_FAUCET_MNEMONIC".into(),
            agent_mnemonic_env: "STRANGECOIN_FAUCET_AGENT_MNEMONIC".into(),
            agent_keystore_dir: PathBuf::from("./data/faucet/agents"),
            allowed_origins: Vec::new(),
        }
    }
}

impl FaucetConfig {
    pub fn load(path: &Path) -> Result<Self, FaucetError> {
        let text = std::fs::read_to_string(path)?;
        let config: Self = toml::from_str(&text)?;
        config.validate()?;
        Ok(config)
    }

    /// Fail-closed validation: testnet/regtest only, loopback-only listeners,
    /// sane limits, and a real captcha endpoint when captcha is enabled.
    pub fn validate(&self) -> Result<(), FaucetError> {
        match self.chain_id {
            strangecoin_core::consensus::CHAIN_ID_MAINNET => {
                return Err(FaucetError::MainnetForbidden)
            }
            strangecoin_core::consensus::CHAIN_ID_TESTNET
            | strangecoin_core::consensus::CHAIN_ID_REGTEST => {}
            other => {
                return Err(FaucetError::Config(format!(
                    "unsupported faucet chain_id {other} (only 2 or 3)"
                )))
            }
        }
        let listen = self.listen()?;
        if !listen.ip().is_loopback() {
            return Err(FaucetError::Config(
                "faucet listener must bind to loopback".into(),
            ));
        }
        let rpc = self.rpc_addr()?;
        if !rpc.ip().is_loopback() {
            return Err(FaucetError::Config(
                "faucet RPC peer must be loopback".into(),
            ));
        }
        if self.state_path.as_os_str().is_empty() || self.keystore_path.as_os_str().is_empty() {
            return Err(FaucetError::Config(
                "state_path and keystore_path are required".into(),
            ));
        }
        if self.derivation_path.is_empty() {
            return Err(FaucetError::Config("derivation_path is required".into()));
        }
        if self.amount_per_request == 0 || self.min_balance == 0 {
            return Err(FaucetError::Config(
                "amount_per_request and min_balance must be positive".into(),
            ));
        }
        if self.requests_per_ip_per_day == 0 || self.requests_per_address_per_day == 0 {
            return Err(FaucetError::Config("daily limits must be >= 1".into()));
        }
        if self.password_env.is_empty() {
            return Err(FaucetError::Config("password_env is required".into()));
        }
        if self.captcha_required {
            parse_loopback_http_url(&self.captcha_verification_url)
                .map_err(|err| FaucetError::Config(format!("invalid captcha endpoint: {err}")))?;
            if self.captcha_secret_env.is_empty() {
                return Err(FaucetError::Config(
                    "captcha_secret_env is required when captcha is enabled".into(),
                ));
            }
        }
        for origin in &self.allowed_origins {
            if !origin.starts_with("http://") && !origin.starts_with("https://") {
                return Err(FaucetError::Config(format!(
                    "allowed_origins entry must be an http(s) origin: {origin}"
                )));
            }
        }
        Ok(())
    }

    pub fn listen(&self) -> Result<SocketAddr, FaucetError> {
        self.listen_addr
            .parse()
            .map_err(|_| FaucetError::Config(format!("bad listen_addr: {}", self.listen_addr)))
    }

    pub fn rpc_addr(&self) -> Result<SocketAddr, FaucetError> {
        self.rpc_http
            .parse()
            .map_err(|_| FaucetError::Config(format!("bad rpc_http: {}", self.rpc_http)))
    }

    pub fn network_name(&self) -> &'static str {
        match self.chain_id {
            2 => "testnet",
            3 => "regtest/devnet",
            _ => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_testnet_and_loopback() {
        let config = FaucetConfig::default();
        assert_eq!(config.chain_id, 3);
        assert!(config.listen().unwrap().ip().is_loopback());
        assert!(!config.captcha_required);
        assert_eq!(config.requests_per_ip_per_day, 1);
    }

    #[test]
    fn mainnet_config_is_rejected_fail_closed() {
        let config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            chain_id: strangecoin_core::consensus::CHAIN_ID_MAINNET,
            ..Default::default()
        };
        assert!(matches!(
            config.validate(),
            Err(FaucetError::MainnetForbidden)
        ));
    }

    #[test]
    fn non_testnet_chain_is_rejected() {
        let config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            chain_id: 99,
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn remote_listener_is_rejected() {
        let config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            listen_addr: "0.0.0.0:8548".into(),
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn captcha_requires_loopback_endpoint_and_secret_env() {
        let mut config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            chain_id: 2,
            captcha_required: true,
            captcha_verification_url: "https://hcaptcha.com/siteverify".into(),
            ..Default::default()
        };
        assert!(config.validate().is_err());
        config.captcha_verification_url = "http://127.0.0.1:8080/verify".into();
        config.captcha_secret_env.clear();
        assert!(config.validate().is_err());
        config.captcha_secret_env = "SECRET_ENV".into();
        assert!(config.validate().is_ok());
    }

    #[test]
    fn zero_limits_and_amounts_are_rejected() {
        let mut config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            amount_per_request: 0,
            ..Default::default()
        };
        assert!(config.validate().is_err());
        config.amount_per_request = 1;
        config.requests_per_address_per_day = 0;
        assert!(config.validate().is_err());
    }
}
