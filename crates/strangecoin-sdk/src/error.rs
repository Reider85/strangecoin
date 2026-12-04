use thiserror::Error;

#[derive(Debug, Error)]
pub enum SdkError {
    #[error("rpc error {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("invalid rpc response: {0}")]
    InvalidResponse(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("wallet error: {0}")]
    Wallet(#[from] strangecoin_wallet::WalletError),
    #[error("core error: {0}")]
    Core(#[from] strangecoin_core::CoreError),
    #[error("abi error: {0}")]
    Abi(#[from] strangecoin_core::abi::AbiError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("hex error: {0}")]
    Hex(#[from] hex::FromHexError),
    #[error("websocket error: {0}")]
    WebSocket(String),
    #[error("node error: {0}")]
    Node(#[from] strangecoin::error::StrangecoinError),
    #[error("read-only call failed: {0}")]
    ReadOnly(String),
    #[error("verification failed: {0}")]
    VerifyMismatch(String),
    #[error("not available: {0}")]
    NotAvailable(String),
    #[error("mcp error: {0}")]
    Mcp(String),
    #[error("acp error: {0}")]
    Acp(String),
    #[error("ACP relay unavailable: {0} (needs agent_acpSend, AI-P09)")]
    AcpRelayUnavailable(String),
    #[error("escrow settlement not wired: {0} (needs AI-P08)")]
    SettlementNotWired(String),
    #[error("session error: {0}")]
    Session(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, SdkError>;
