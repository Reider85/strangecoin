//! S4-core-P06: standalone faucet configuration (ops service only — not part
//! of the node's `Config`, never stores secrets). All secrets are read from
//! environment variables named by the `*_env` keys.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::client_ip;
use super::error::FaucetError;
use super::http::parse_loopback_http_url;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8548";
pub const DEFAULT_RPC_HTTP: &str = "127.0.0.1:8545";
pub const DEFAULT_CHAIN_ID: u32 = 3;
pub const DEFAULT_AMOUNT: u64 = 1000;
pub const DEFAULT_MIN_BALANCE: u64 = 10_000;
pub const DEFAULT_DERIVATION_PATH: &str = "m/44'/1234'/0'/0/0";
/// S5-core-P06 (ADR-0032): default paymaster contract target for
/// `faucet fund-paymaster`. Placeholder until the operator sets a real address.
pub const DEFAULT_PAYMASTER_ADDRESS: &str = "sc1paymaster";
pub const DEFAULT_PAYMASTER_DEPOSIT_AMOUNT: u64 = 1000;
/// `paymaster_wat()` accepts at most 80 address bytes (WAT `$deposit` cap).
pub const MAX_PAYMASTER_ADDRESS_LEN: usize = 80;

/// BF-S4-P02: the captcha backend. `Loopback` keeps the dev-mode verifier
/// behind the operator's TLS reverse proxy; the direct providers verify
/// against their canonical HTTPS `siteverify` endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CaptchaProvider {
    #[default]
    Loopback,
    Hcaptcha,
    Turnstile,
}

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
    pub captcha_provider: CaptchaProvider,
    pub captcha_verification_url: String,
    pub captcha_secret_env: String,
    pub password_env: String,
    pub mnemonic_env: String,
    pub agent_mnemonic_env: String,
    pub agent_keystore_dir: PathBuf,
    pub allowed_origins: Vec<String>,
    /// BF-S4-P02: trust `X-Forwarded-For` from the configured loopback proxies.
    pub trusted_proxy_headers: bool,
    pub trusted_proxy_cidrs: Vec<String>,
    /// S5-core-P06 (ADR-0032): on-chain paymaster deposit target.
    pub paymaster_address: String,
    pub paymaster_deposit_amount: u64,
}

/// S5-core-P06: loose paymaster address shape check. Full bech32 decoding is
/// deliberately not applied — devnet operators use placeholders such as
/// `sc1paymaster` — but empty, oversized, whitespace and clearly non-address
/// values fail closed before any transaction is signed.
pub fn validate_paymaster_address(address: &str) -> Result<(), FaucetError> {
    if address.is_empty() || address.len() > MAX_PAYMASTER_ADDRESS_LEN {
        return Err(FaucetError::Config(format!(
            "paymaster_address must be 1..={MAX_PAYMASTER_ADDRESS_LEN} bytes"
        )));
    }
    if address.chars().any(char::is_whitespace) {
        return Err(FaucetError::Config(
            "paymaster_address must not contain whitespace".into(),
        ));
    }
    if !(address.starts_with("sc1")
        || address.starts_with("tsc1")
        || address.starts_with("rsc1")
        || address.starts_with("0x"))
    {
        return Err(FaucetError::Config(format!(
            "paymaster_address must be an sc1/tsc1/rsc1 or 0x address: {address}"
        )));
    }
    Ok(())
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
            captcha_provider: CaptchaProvider::Loopback,
            captcha_verification_url: "http://127.0.0.1:1/verify".into(),
            captcha_secret_env: "STRANGECOIN_FAUCET_CAPTCHA_SECRET".into(),
            password_env: "STRANGECOIN_FAUCET_PASSWORD".into(),
            mnemonic_env: "STRANGECOIN_FAUCET_MNEMONIC".into(),
            agent_mnemonic_env: "STRANGECOIN_FAUCET_AGENT_MNEMONIC".into(),
            agent_keystore_dir: PathBuf::from("./data/faucet/agents"),
            allowed_origins: Vec::new(),
            trusted_proxy_headers: false,
            trusted_proxy_cidrs: Vec::new(),
            paymaster_address: DEFAULT_PAYMASTER_ADDRESS.into(),
            paymaster_deposit_amount: DEFAULT_PAYMASTER_DEPOSIT_AMOUNT,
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
        client_ip::validate(self)?;
        if self.captcha_required {
            if self.captcha_provider == CaptchaProvider::Loopback {
                parse_loopback_http_url(&self.captcha_verification_url).map_err(|err| {
                    FaucetError::Config(format!("invalid captcha endpoint: {err}"))
                })?;
            }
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
        validate_paymaster_address(&self.paymaster_address)?;
        if self.paymaster_deposit_amount == 0 {
            return Err(FaucetError::Config(
                "paymaster_deposit_amount must be positive".into(),
            ));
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
    fn captcha_provider_selects_the_endpoint_and_requires_a_secret() {
        let mut config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            chain_id: 2,
            captcha_required: true,
            captcha_provider: CaptchaProvider::Hcaptcha,
            captcha_secret_env: String::new(),
            ..Default::default()
        };
        // BF-S4-P02: the direct provider URL is a constant, so the legacy
        // loopback URL default is ignored rather than rejected.
        assert!(config.validate().is_err(), "secret env is still required");
        config.captcha_secret_env = "SECRET_ENV".into();
        assert!(config.validate().is_ok());
        config.captcha_provider = CaptchaProvider::Turnstile;
        assert!(config.validate().is_ok());
        config.captcha_provider = CaptchaProvider::Loopback;
        config.captcha_verification_url = "https://hcaptcha.com/siteverify".into();
        assert!(config.validate().is_err(), "loopback mode stays strict");
        config.captcha_verification_url = "http://127.0.0.1:8080/verify".into();
        assert!(config.validate().is_ok());
    }

    #[test]
    fn trusted_proxy_config_is_fail_closed() {
        let mut config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            ..Default::default()
        };
        assert!(config.validate().is_ok());
        config.trusted_proxy_cidrs = vec!["127.0.0.1/32".into()];
        assert!(
            config.validate().is_err(),
            "CIDRs without the flag are inert"
        );
        config.trusted_proxy_headers = true;
        assert!(config.validate().is_ok());
        config.trusted_proxy_cidrs = vec!["0.0.0.0/0".into()];
        assert!(config.validate().is_err());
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

    #[test]
    fn paymaster_config_defaults_and_loose_address_check() {
        let config = FaucetConfig {
            keystore_path: PathBuf::from("k.json"),
            ..Default::default()
        };
        assert_eq!(config.paymaster_address, DEFAULT_PAYMASTER_ADDRESS);
        assert_eq!(
            config.paymaster_deposit_amount,
            DEFAULT_PAYMASTER_DEPOSIT_AMOUNT
        );
        assert!(config.validate().is_ok());
        assert!(validate_paymaster_address("rsc1paymaster").is_ok());
        assert!(validate_paymaster_address("0x08").is_ok());
        assert!(validate_paymaster_address("").is_err());
        assert!(validate_paymaster_address("not-an-address").is_err());
        assert!(validate_paymaster_address(&"a".repeat(MAX_PAYMASTER_ADDRESS_LEN + 1)).is_err());

        let mut bad = config;
        bad.paymaster_deposit_amount = 0;
        assert!(bad.validate().is_err());
        bad.paymaster_deposit_amount = DEFAULT_PAYMASTER_DEPOSIT_AMOUNT;
        bad.paymaster_address = "bad address".into();
        assert!(bad.validate().is_err());
    }
}
