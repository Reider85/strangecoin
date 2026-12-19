use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid signature")]
    InvalidSignature,
    #[error("invalid nonce: expected {expected}, got {got}")]
    InvalidNonce { expected: u64, got: u64 },
    #[error("invalid chain_id: expected {expected}, got {got}")]
    InvalidChainId { expected: u32, got: u32 },
    #[error("block difficulty mismatch")]
    InvalidDifficulty,
    #[error("block timestamp too old: must be > median time past of last 11 blocks")]
    TimestampTooOld,
    #[error("block timestamp in future: must be <= now + 2 hours")]
    TimestampInFuture,
    #[error("genesis mismatch: expected {expected:?}, got {got:?}")]
    GenesisMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("hex decode error: {0}")]
    HexError(#[from] hex::FromHexError),
    #[error("secp256k1 error: {0}")]
    Secp256k1Error(#[from] secp256k1::Error),
    #[error("invalid coinbase amount: expected {expected}, got {got}")]
    InvalidCoinbaseAmount { expected: u64, got: u64 },
    #[error("insufficient balance for {sender}: have {available}, need {required}")]
    InsufficientBalance {
        sender: String,
        available: u64,
        required: u64,
    },
    #[error("arithmetic overflow in state transition")]
    StateOverflow,
    #[error("state root mismatch: expected {expected:?}, got {got:?}")]
    StateRootMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("post-state root mismatch: block commits to {expected:?}, recomputed {got:?}")]
    PostStateRootMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("tx root mismatch: expected {expected:?}, got {got:?}")]
    TxRootMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("receipts root mismatch: expected {expected:?}, got {got:?}")]
    ReceiptsRootMismatch { expected: [u8; 32], got: [u8; 32] },
    #[error("witness verification failed")]
    WitnessVerificationFailed,
    /// BF-S3-P03: a Create/Call block cannot be verified stateless — the
    /// light client must fall back to a full node (variant B, fail-closed).
    #[error("stateless verification does not support contract blocks: use full-node replay")]
    ContractBlockUnsupported,
    #[error("proof account mismatch: claimed account not found in trie state")]
    ProofAccountMismatch,
    /// S4-res-P03: v1 remains readable, v2 is the current format; anything
    /// else is rejected by the decoder before allocation.
    #[error("unsupported witness format version: {got} (supported: 1, 2)")]
    WitnessVersionUnsupported { got: u8 },
    #[error("witness storage proof failed for contract {contract}, slot {slot:?}")]
    WitnessStorageProofFailed { contract: String, slot: [u8; 32] },
    #[error("witness code preimage does not match code_hash for {address}")]
    WitnessCodeHashMismatch { address: String },
    #[error("witness verify gas limit exceeded: {total} > {limit}")]
    WitnessGasLimitExceeded { total: u64, limit: u64 },
    #[error("invalid address checksum")]
    InvalidAddressChecksum,
    #[error("invalid address format: {reason}")]
    InvalidAddressFormat { reason: String },
    #[error("unknown address HRP: {hrp}")]
    UnknownAddressHrp { hrp: String },
    #[error("unknown network ID: {network_id}")]
    UnknownNetworkId { network_id: u32 },
    #[error("bech32 encode error: {0}")]
    Bech32EncodeError(#[from] bech32::EncodeError),
    #[error("header hash mismatch: expected {expected}, got {got}")]
    HeaderHashMismatch { expected: String, got: String },
    #[error("unsupported transaction type for this operation: {reason}")]
    UnsupportedTxType { reason: String },
    #[error("invalid contract deploy: {reason}")]
    InvalidContractDeploy { reason: String },
    #[error("invalid gas limit: {reason}")]
    InvalidGasLimit { reason: String },
    #[error("vm execution failed: {0}")]
    VmExecution(#[from] crate::vm::VmError),
    /// S5-core-P03: invalid EIP-1559 transaction fee fields.
    #[error("invalid fee fields: {reason}")]
    InvalidFeeFields { reason: String },
    /// S5-core-P03: header base fee does not equal `next_base_fee(parent…)`.
    #[error("base fee mismatch: expected {expected}, got {got}")]
    BaseFeeMismatch { expected: u64, got: u64 },
    /// S5-core-P03: invariant #20 violation (burn + tip != total fees).
    #[error("fee invariant #20 violated: burned {burned} + miner {miner} != total {total}")]
    FeeInvariantViolation { burned: u64, miner: u64, total: u64 },
    /// S5-core-P04: malformed sealed envelope at wire/validation admission.
    #[error("invalid sealed envelope: {reason}")]
    InvalidSealedEnvelope { reason: String },
    /// S5-core-P05: UserOps / EntryPoint 0x08 before SCIP-6 activation.
    #[error("account abstraction is not active at height {height}")]
    UserOpNotActive { height: u64 },
    /// S5-core-P05: delegated validation failed (bounded gas, scope, solvency).
    #[error("user operation validation failed: {reason}")]
    UserOpValidationFailed { reason: String },
    /// S5-core-P07: validator deposits before SCIP-7 activation.
    #[error("staking is not active at height {height}")]
    StakingNotActive { height: u64 },
    /// S5-core-P07: deposit below the genesis min stake (ARCHITECT §7.5).
    #[error("deposit {amount} is below the minimum stake {minimum}")]
    BelowMinStake { amount: u64, minimum: u64 },
    /// S5-core-P07: deposit above the max fraction of total supply.
    #[error("deposit {amount} is above the maximum stake {maximum}")]
    AboveMaxStake { amount: u64, maximum: u64 },
    /// S5-core-P07: malformed validator identifier.
    #[error("invalid validator: {reason}")]
    InvalidValidator { reason: String },
    /// S5-core-P07: withdrawal exceeds the recorded deposit or is zero.
    #[error("invalid withdrawal: {reason}")]
    WithdrawalInvalid { reason: String },
}
