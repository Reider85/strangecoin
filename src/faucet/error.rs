//! S4-core-P06: faucet error surface shared by the CLI, the service and the
//! HTTP layer. `code()` is the stable string consumed by the S4-ui-P03 web
//! form (honest error states — no fabricated success).

use thiserror::Error;

#[derive(Debug, Error)]
pub enum FaucetError {
    #[error("invalid faucet config: {0}")]
    Config(String),
    #[error("faucet config parse failed: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("hex error: {0}")]
    Hex(#[from] hex::FromHexError),
    #[error("wallet error: {0}")]
    Wallet(#[from] strangecoin_wallet::WalletError),
    #[error("storage error: {0}")]
    Storage(#[from] strangecoin_storage::StorageError),
    #[error("core error: {0}")]
    Core(#[from] strangecoin_core::CoreError),
    #[error("rpc error: {0}")]
    Rpc(String),
    #[error("chain mismatch: faucet configured {expected}, node reports {actual}")]
    ChainMismatch { expected: u32, actual: u32 },
    #[error("mainnet chain_id is forbidden for a faucet")]
    MainnetForbidden,
    #[error("rate limited ({scope}): retry after {retry_after_sec}s")]
    RateLimited {
        scope: &'static str,
        retry_after_sec: u64,
    },
    #[error("captcha verification failed: {0}")]
    CaptchaFailed(String),
    #[error("client IP cannot be trusted: {0}")]
    UntrustedProxyHeaders(String),
    #[error("hot wallet balance {balance} is below minimum {minimum}")]
    WalletLow { balance: u64, minimum: u64 },
    #[error("invalid address: {0}")]
    InvalidAddress(String),
    #[error("agent funding failed: {0}")]
    Agent(String),
    #[error("paymaster funding failed: {0}")]
    Paymaster(String),
}

impl FaucetError {
    /// Stable machine-readable code for the HTTP error body.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) | Self::Toml(_) => "bad_config",
            Self::MainnetForbidden | Self::ChainMismatch { .. } => "chain_mismatch",
            Self::RateLimited { .. } => "rate_limited",
            Self::CaptchaFailed(_) => "captcha_failed",
            Self::UntrustedProxyHeaders(_) => "bad_proxy_headers",
            Self::WalletLow { .. } => "wallet_low",
            Self::InvalidAddress(_) => "invalid_address",
            Self::Agent(_) => "agent_funding_failed",
            Self::Paymaster(_) => "paymaster_funding_failed",
            Self::Rpc(_) | Self::Io(_) | Self::Storage(_) => "upstream_unavailable",
            Self::Wallet(_) | Self::Core(_) | Self::Json(_) | Self::Hex(_) => "internal_error",
        }
    }

    pub fn http_status(&self) -> u16 {
        match self.code() {
            "rate_limited" => 429,
            "chain_mismatch" | "captcha_failed" | "invalid_address" | "bad_config"
            | "bad_proxy_headers" => 400,
            "upstream_unavailable" | "wallet_low" => 503,
            _ => 500,
        }
    }

    pub fn retry_after_sec(&self) -> Option<u64> {
        match self {
            Self::RateLimited {
                retry_after_sec, ..
            } => Some(*retry_after_sec),
            _ => None,
        }
    }
}
