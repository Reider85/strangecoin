//! # Lock Ordering
//!
//! To prevent deadlocks, locks must always be acquired in this order:
//!
//! 1. **blockchain** (via `BlockchainFacade`, internally `RwLock<Blockchain>`) — outer, first.
//!    The blockchain is the top-level container owning chain, balances, mempool.
//!    See `ARCHITECT3.md §3.4`: state_cache is the sole read path for balances,
//!    facade is the sole entry point.
//!
//! 2. **wallet** (file-based keystore lock, future in-memory lock) — inner, second.
//!    Wallet is a peripheral entity; access occurs in context of a known account.
//!
//! Never acquire wallet lock while holding blockchain write lock from a different call site.
//! Read locks on blockchain may be held while acquiring wallet lock.
//! This ordering is enforced by the deadlock test in `tests/concurrency.rs`.
//!
//! **S3-P07 / ADR-0024 (§Decision "Concurrency")**: the innermost
//! `Arc<Mutex<DB>>` LevelDB level of Stage 1/2 is **gone** — `rocksdb::DB`
//! is `Send + Sync` and the engine takes no lock of its own, so
//! persistence happens under the `blockchain` lock directly (no nesting).
//! S3-P08 removed the transitional `engine = "leveldb"` backend together
//! with this lock level's last call sites.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StrangecoinError {
    #[error("invalid signature")]
    InvalidSignature,
    #[error("invalid nonce: expected {expected}, got {got}")]
    InvalidNonce { expected: u64, got: u64 },
    #[error("invalid chain_id: expected {expected}, got {got}")]
    InvalidChainId { expected: u32, got: u32 },
    #[error("block difficulty mismatch")]
    InvalidDifficulty,
    #[error("size limit exceeded: {0}")]
    SizeLimitExceeded(&'static str),
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    SerializationError(#[from] serde_json::Error),
    /// `strangecoin-storage` backend (S3-P07): I/O, RocksDB, corruption
    /// and schema-version failures — fail-closed, never repaired silently.
    /// Also the error type of the S3-P08 LevelDB → RocksDB one-shot
    /// migration (the transitional `LeveldbError` variant died with the
    /// LevelDB engine in S3-P08).
    #[error("storage error: {0}")]
    Storage(#[from] strangecoin_storage::StorageError),
    #[error("block timestamp too old: must be > median time past of last 11 blocks")]
    TimestampTooOld,
    #[error("block timestamp in future: must be <= now + 2 hours")]
    TimestampInFuture,
    #[error("genesis mismatch: expected {expected:?}, got {got:?}")]
    GenesisMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("peer banned: rate limit exceeded")]
    PeerBanned,
    /// S5-core-P05: AA bundler/userop path is opt-in via `[aa] bundler_enabled`
    /// in config.toml (never a live toggle).
    #[error("account abstraction bundler is disabled (set [aa] bundler_enabled in config.toml and restart)")]
    AaDisabled,
    #[error("account abstraction is not active at height {height} (SCIP-6)")]
    AaNotActive { height: u64 },
    #[error("invalid user operation: {0}")]
    InvalidUserOp(String),
    /// S5-core-P07: validator deposits are gated by SCIP-7 activation.
    #[error("staking is not active at height {height} (SCIP-7)")]
    StakingNotActive { height: u64 },
    #[error("invalid validator deposit: {0}")]
    InvalidDeposit(String),
    #[error("hex decode error: {0}")]
    HexError(#[from] hex::FromHexError),
    #[error("secp256k1 error: {0}")]
    Secp256k1Error(#[from] secp256k1::Error),
    #[error("invalid coinbase amount: expected {expected}, got {got}")]
    InvalidCoinbaseAmount { expected: u64, got: u64 },
    #[error("mempool full: max {0} transactions")]
    MempoolFull(usize),
    #[error("duplicate transaction")]
    DuplicateTx,
    #[error("insufficient balance: have {available}, need {required}")]
    InsufficientBalance { available: u64, required: u64 },
    #[error("config error: {0}")]
    ConfigError(String),
    #[error("grant blocks are disabled (allow_grant_blocks = false)")]
    GrantBlocksDisabled,
    #[error("invalid block: {0}")]
    InvalidBlock(String),
    #[error("invalid HELLO message")]
    InvalidHelloMessage,
    #[error("foreign network: peer {peer} has network_id {got}, expected {expected}")]
    ForeignNetworkId {
        peer: String,
        expected: u32,
        got: u32,
    },
    #[error("genesis network_id {network_id} does not match chain_id {chain_id}")]
    GenesisNetworkMismatch { network_id: u32, chain_id: u32 },
    #[error("rbf feerate too low: need >= {needed}, got {got}")]
    RbfFeerateTooLow { needed: u64, got: u64 },
    #[error("rbf replacement limit reached: max {0} sequential replacements")]
    RbfReplacementLimit(u32),
    #[error("block gas limit exceeded: total {total}, limit {limit}")]
    BlockGasLimitExceeded { total: u64, limit: u64 },
    /// MCP server failure (AI-P02): transport/dispatch errors surfaced at
    /// the CLI boundary (`--mcp-stdio`) or the HTTP listener task.
    #[error("mcp error: {0}")]
    Mcp(String),
    /// S5-core-P04: the encrypted mempool path is disabled
    /// (`[mempool] encrypted_mode = false`, the default).
    #[error("encrypted mempool mode is disabled ([mempool] encrypted_mode = false)")]
    EncryptedMempoolDisabled,
    /// S5-core-P04: sealed-envelope admission rejected (caps, duplicate
    /// ciphertext commitment, fee floor, chain id).
    #[error("sealed transaction rejected: {0}")]
    SealedRejected(String),
}

// S4-res-P04: the wallet implementation now lives in `strangecoin-wallet`.
// Map its error back to the historical `ConfigError` string so operator-facing
// text at the node boundary does not change.
impl From<strangecoin_wallet::WalletError> for StrangecoinError {
    fn from(e: strangecoin_wallet::WalletError) -> Self {
        StrangecoinError::ConfigError(e.to_string())
    }
}

impl From<strangecoin_core::CoreError> for StrangecoinError {
    fn from(e: strangecoin_core::CoreError) -> Self {
        match e {
            strangecoin_core::CoreError::InvalidSignature => StrangecoinError::InvalidSignature,
            strangecoin_core::CoreError::InvalidNonce { expected, got } => {
                StrangecoinError::InvalidNonce { expected, got }
            }
            strangecoin_core::CoreError::InvalidChainId { expected, got } => {
                StrangecoinError::InvalidChainId { expected, got }
            }
            strangecoin_core::CoreError::InvalidDifficulty => StrangecoinError::InvalidDifficulty,
            strangecoin_core::CoreError::TimestampTooOld => StrangecoinError::TimestampTooOld,
            strangecoin_core::CoreError::TimestampInFuture => StrangecoinError::TimestampInFuture,
            strangecoin_core::CoreError::GenesisMismatch { expected, got } => {
                StrangecoinError::GenesisMismatch { expected, got }
            }
            strangecoin_core::CoreError::HexError(e) => StrangecoinError::HexError(e),
            strangecoin_core::CoreError::Secp256k1Error(e) => StrangecoinError::Secp256k1Error(e),
            strangecoin_core::CoreError::InvalidCoinbaseAmount { expected, got } => {
                StrangecoinError::InvalidCoinbaseAmount { expected, got }
            }
            strangecoin_core::CoreError::InsufficientBalance {
                sender: _,
                available,
                required,
            } => StrangecoinError::InsufficientBalance {
                available,
                required,
            },
            strangecoin_core::CoreError::StateOverflow => {
                StrangecoinError::ConfigError("arithmetic overflow in state transition".to_string())
            }
            strangecoin_core::CoreError::StateRootMismatch { expected, got } => {
                StrangecoinError::ConfigError(format!(
                    "state root mismatch: expected {:?}, got {:?}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::PostStateRootMismatch { expected, got } => {
                StrangecoinError::ConfigError(format!(
                    "post-state root mismatch: block commits to {:?}, recomputed {:?}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::TxRootMismatch { expected, got } => {
                StrangecoinError::ConfigError(format!(
                    "tx root mismatch: expected {:?}, got {:?}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::WitnessVerificationFailed => {
                StrangecoinError::ConfigError("witness verification failed".to_string())
            }
            strangecoin_core::CoreError::WitnessVersionUnsupported { got } => {
                StrangecoinError::ConfigError(format!(
                    "unsupported witness format version: {got} (supported: 1, 2)"
                ))
            }
            strangecoin_core::CoreError::WitnessStorageProofFailed { contract, slot } => {
                StrangecoinError::ConfigError(format!(
                    "witness storage proof failed: contract {contract}, slot {}",
                    hex::encode(slot)
                ))
            }
            strangecoin_core::CoreError::WitnessCodeHashMismatch { address } => {
                StrangecoinError::ConfigError(format!(
                    "witness code preimage does not match code_hash for {address}"
                ))
            }
            strangecoin_core::CoreError::WitnessGasLimitExceeded { total, limit } => {
                StrangecoinError::ConfigError(format!(
                    "stateless witness verify gas limit exceeded: {total} > {limit}"
                ))
            }
            strangecoin_core::CoreError::ReceiptsRootMismatch { expected, got } => {
                StrangecoinError::InvalidBlock(format!(
                    "receipts root mismatch: expected {:?}, got {:?}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::ContractBlockUnsupported => {
                StrangecoinError::InvalidBlock(
                    "stateless verification does not support contract blocks; use full-node replay"
                        .to_string(),
                )
            }
            strangecoin_core::CoreError::ProofAccountMismatch => StrangecoinError::ConfigError(
                "proof account mismatch: claimed account not found in trie state".to_string(),
            ),
            strangecoin_core::CoreError::InvalidAddressChecksum => {
                StrangecoinError::ConfigError("invalid address checksum".to_string())
            }
            strangecoin_core::CoreError::InvalidAddressFormat { reason } => {
                StrangecoinError::ConfigError(format!("invalid address format: {}", reason))
            }
            strangecoin_core::CoreError::UnknownAddressHrp { hrp } => {
                StrangecoinError::ConfigError(format!("unknown address HRP: {}", hrp))
            }
            strangecoin_core::CoreError::UnknownNetworkId { network_id } => {
                StrangecoinError::ConfigError(format!("unknown network ID: {}", network_id))
            }
            strangecoin_core::CoreError::Bech32EncodeError(e) => {
                StrangecoinError::ConfigError(format!("bech32 encode error: {}", e))
            }
            strangecoin_core::CoreError::HeaderHashMismatch { expected, got } => {
                StrangecoinError::InvalidBlock(format!(
                    "header hash mismatch: expected {}, got {}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::UnsupportedTxType { reason } => {
                StrangecoinError::InvalidBlock(format!("unsupported tx type: {}", reason))
            }
            strangecoin_core::CoreError::InvalidContractDeploy { reason } => {
                StrangecoinError::InvalidBlock(format!("invalid contract deploy: {}", reason))
            }
            strangecoin_core::CoreError::InvalidGasLimit { reason } => {
                StrangecoinError::InvalidBlock(format!("invalid gas limit: {}", reason))
            }
            strangecoin_core::CoreError::VmExecution(err) => {
                StrangecoinError::InvalidBlock(format!("vm execution failed: {}", err))
            }
            strangecoin_core::CoreError::InvalidFeeFields { reason } => {
                StrangecoinError::InvalidBlock(format!("invalid fee fields: {}", reason))
            }
            strangecoin_core::CoreError::BaseFeeMismatch { expected, got } => {
                StrangecoinError::InvalidBlock(format!(
                    "base fee mismatch: expected {}, got {}",
                    expected, got
                ))
            }
            strangecoin_core::CoreError::FeeInvariantViolation {
                burned,
                miner,
                total,
            } => StrangecoinError::InvalidBlock(format!(
                "fee invariant #20 violated: {} + {} != {}",
                burned, miner, total
            )),
            strangecoin_core::CoreError::InvalidSealedEnvelope { reason } => {
                StrangecoinError::InvalidBlock(format!("invalid sealed envelope: {}", reason))
            }
            strangecoin_core::CoreError::UserOpNotActive { height } => {
                StrangecoinError::AaNotActive { height }
            }
            strangecoin_core::CoreError::UserOpValidationFailed { reason } => {
                StrangecoinError::InvalidUserOp(reason)
            }
            strangecoin_core::CoreError::StakingNotActive { height } => {
                StrangecoinError::StakingNotActive { height }
            }
            strangecoin_core::CoreError::BelowMinStake { amount, minimum } => {
                StrangecoinError::InvalidDeposit(format!(
                    "deposit {amount} is below the minimum stake {minimum}"
                ))
            }
            strangecoin_core::CoreError::AboveMaxStake { amount, maximum } => {
                StrangecoinError::InvalidDeposit(format!(
                    "deposit {amount} is above the maximum stake {maximum}"
                ))
            }
            strangecoin_core::CoreError::InvalidValidator { reason } => {
                StrangecoinError::InvalidDeposit(format!("invalid validator: {reason}"))
            }
            strangecoin_core::CoreError::WithdrawalInvalid { reason } => {
                StrangecoinError::InvalidDeposit(format!("invalid withdrawal: {reason}"))
            }
        }
    }
}
