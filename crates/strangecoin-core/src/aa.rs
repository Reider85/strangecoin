//! Account Abstraction pure core (S5-core-P05, ADR-0041, SCIP-0006).
//!
//! `UserOperation` is a first-class, separately-mempooled request. It is NOT a
//! `Transaction` variant: the bundler wraps a canonical bundle into an ordinary
//! `Transaction::Call` to the EntryPoint precompile `0x08`. Consequently the
//! shared `FORMAT_VERSION`/genesis hashes are untouched; this codec has its own
//! version byte, exactly like the witness and sealed-envelope codecs.
//!
//! Determinism (V-21): pure functions only — no wall clock, no RNG, no I/O.
//! Session-key TTL and every bound are block-height/gas based.

use std::collections::HashSet;

use crate::abi::{method_selector, AbiParam, AbiType};
use crate::consensus::recover_pubkey_from_sig;
use crate::vm::BLOCK_GAS_LIMIT;

/// SCIP-6 consensus version (ADR-0037 allocation in `STAGE5_SCIP_VERSIONS`).
pub const ACCOUNT_ABSTRACTION_CONSENSUS_VERSION: u32 = 5;

/// Independent UserOperation codec version.
pub const USER_OP_FORMAT_VERSION: u8 = 1;

/// Base gas of an EntryPoint call; declared operation gas is added on top.
pub const ENTRY_POINT_BASE_GAS: u64 = 100;

/// Hard cap on delegated `validateUserOp` gas. An attacker-controlled account
/// must not be able to spend unbounded block gas during validation (ADR-0041 §3).
pub const VALIDATE_USER_OP_GAS_LIMIT: u64 = 100_000;

/// Maximum lengths of the variable UserOp fields (fail-closed before decoding).
pub const MAX_USER_OP_INIT_CODE: usize = 8 * 1024;
pub const MAX_USER_OP_CALL_DATA: usize = 16 * 1024;
pub const MAX_USER_OP_PAYMASTER_DATA: usize = 4 * 1024;
pub const MAX_USER_OP_SIGNATURE: usize = 512;
pub const MAX_BUNDLE_OPS: usize = 64;

/// Typed failures of the UserOp codec and admission rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UserOpError {
    #[error("unsupported UserOperation format version: {got}")]
    VersionUnsupported { got: u8 },
    #[error("truncated UserOperation encoding")]
    Truncated,
    #[error("trailing bytes in UserOperation encoding")]
    TrailingBytes,
    #[error("absurd length in UserOperation encoding")]
    AbsurdLength,
    #[error("UserOperation sender must not be empty")]
    EmptySender,
    #[error("initCode too large: {got} > {limit}")]
    InitCodeTooLarge { got: usize, limit: usize },
    #[error("callData too large: {got} > {limit}")]
    CallDataTooLarge { got: usize, limit: usize },
    #[error("paymasterAndData too large: {got} > {limit}")]
    PaymasterDataTooLarge { got: usize, limit: usize },
    #[error("signature too large: {got} > {limit}")]
    SignatureTooLarge { got: usize, limit: usize },
    #[error("validation gas {got} exceeds cap {limit}")]
    ValidationGasTooLarge { got: u64, limit: u64 },
    #[error("execution gas {got} exceeds block limit {limit}")]
    ExecutionGasTooLarge { got: u64, limit: u64 },
    #[error("bundle gas {got} exceeds block limit {limit}")]
    BundleGasTooLarge { got: u64, limit: u64 },
    #[error("fee fields: {0}")]
    FeeFields(String),
    #[error("paymaster deposit {deposit} below required {required}")]
    PaymasterInsolvent { deposit: u64, required: u64 },
    #[error("bundle contains too many operations: {got} > {limit}")]
    BundleTooLarge { got: usize, limit: usize },
}

/// Declarated gas bounds of a UserOperation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserGasLimits {
    pub validation: u64,
    pub execution: u64,
}

impl UserGasLimits {
    /// Total declared gas of one operation (saturating — admission rejects
    /// anything above `BLOCK_GAS_LIMIT`).
    pub fn total(self) -> u64 {
        self.validation.saturating_add(self.execution)
    }
}

/// ERC-4337-style operation handled by the EntryPoint precompile `0x08`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserOperation {
    pub sender: String,
    pub nonce: u64,
    pub init_code: Vec<u8>,
    pub call_data: Vec<u8>,
    pub gas_limits: UserGasLimits,
    pub max_fee_per_gas: u64,
    pub max_priority_fee_per_gas: u64,
    pub paymaster_and_data: Vec<u8>,
    pub signature: Vec<u8>,
}

impl UserOperation {
    /// Effective tip used for pool ordering and RBF (pure fee-market rule).
    pub fn effective_tip(&self, base_fee: u64) -> u64 {
        self.max_priority_fee_per_gas
            .min(self.max_fee_per_gas.saturating_sub(base_fee))
    }

    /// Identity of the operation (separate namespace from `txid`).
    pub fn hash(&self) -> [u8; 32] {
        user_op_hash(self)
    }
}

/// `handleOps(bytes)` selector of the EntryPoint, derived from the canonical
/// ABI name — a drift here breaks every bundled call (golden-vector rule).
pub fn entry_point_selector() -> [u8; 4] {
    method_selector("handleOps", &[AbiParam::new("ops", AbiType::Bytes)])
}

/// `validateUserOp` selector used for the delegated staticcall into the
/// account contract.
pub fn validate_user_op_selector() -> [u8; 4] {
    method_selector("validateUserOp", &[AbiParam::new("op", AbiType::Bytes)])
}

/// Pure session-key scope check: `(target, method)` plus a block-height TTL.
/// No wall clock — `valid_until` is a height.
pub fn session_key_in_scope(
    target: &str,
    method: &[u8; 4],
    allowed_target: &str,
    allowed_method: &[u8; 4],
    height: u64,
    valid_until: u64,
) -> bool {
    target == allowed_target && method == allowed_method && height <= valid_until
}

/// Pure social-recovery check: count distinct guardians whose 65-byte
/// recoverable signature over `message` matches their address. Guardians are
/// sorted before aggregation by the caller; duplicates never count twice.
pub fn social_recovery_approved(
    guardians: &[String],
    threshold: u32,
    approvals: &[(String, Vec<u8>)],
    message: &[u8],
    chain_id: u32,
) -> bool {
    if threshold == 0 || threshold as usize > guardians.len() {
        return false;
    }
    let mut seen = HashSet::new();
    let mut count = 0u32;
    for (guardian, signature) in approvals {
        if !guardians.contains(guardian) || !seen.insert(guardian.as_str()) {
            continue;
        }
        let Ok(public) = recover_pubkey_from_sig(signature, message) else {
            continue;
        };
        let Ok(address) = crate::address::encode_address(&public, chain_id) else {
            continue;
        };
        if address == *guardian {
            count += 1;
        }
    }
    count >= threshold
}

/// Paymaster address encoded as a 4-byte BE length + UTF-8 address prefix of
/// `paymaster_and_data` (the remaining bytes are the v1 hook data).
pub fn paymaster_address(op: &UserOperation) -> Option<String> {
    if op.paymaster_and_data.len() < 4 {
        return None;
    }
    let len = u32::from_be_bytes([
        op.paymaster_and_data[0],
        op.paymaster_and_data[1],
        op.paymaster_and_data[2],
        op.paymaster_and_data[3],
    ]) as usize;
    if len == 0 || len > 80 || op.paymaster_and_data.len() < 4 + len {
        return None;
    }
    String::from_utf8(op.paymaster_and_data[4..4 + len].to_vec()).ok()
}

/// Version byte of the opaque paymaster hook payload (ADR-0032 §3).
pub const PAYMASTER_HOOK_FORMAT_VERSION: u8 = 1;

/// Hard gas cap for a `postOp` settlement frame.
pub const PAYMASTER_HOOK_GAS_LIMIT: u64 = 50_000;

/// Default height-window length for per-agent sponsor quotas (ADR-0032 §4).
pub const DEFAULT_QUOTA_WINDOW_BLOCKS: u64 = 2016;

/// Consensus-visible deposit floor enforced by `postOp` (ADR-0032 §4/§5).
/// Node config may raise it, never lower it.
pub const PAYMASTER_DEPOSIT_FLOOR: u64 = 1000;

/// Typed failures of the paymaster policy / `postOp` settlement rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PaymasterError {
    #[error("paymaster hook version {got} unsupported (expected {expected})")]
    VersionUnsupported { got: u8, expected: u8 },
    #[error("paymaster hook data truncated")]
    Truncated,
    #[error("paymaster hook data trailing bytes")]
    TrailingBytes,
    #[error("paymaster hook data too large: {got} > {limit}")]
    HookTooLarge { got: usize, limit: usize },
    #[error("agent {agent} not in paymaster whitelist")]
    NotWhitelisted { agent: String },
    #[error("method selector not allowed by paymaster policy")]
    MethodDenied,
    #[error("declared gas {gas} exceeds policy cap {limit}")]
    GasTooHigh { gas: u64, limit: u64 },
    #[error("sponsor quota exhausted: {used} >= {limit} in window {window}")]
    QuotaExhausted { used: u64, limit: u64, window: u64 },
    #[error("paymaster deposit {deposit} below required {required}")]
    Insolvent { deposit: u64, required: u64 },
    #[error("paymaster deposit {deposit} below floor {floor} after settlement")]
    BelowFloor { deposit: u64, floor: u64 },
}

/// Parsed v1 sponsor envelope carried by `UserOperation::paymaster_and_data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaymasterSponsor {
    pub address: String,
    pub window: u64,
    pub signature: [u8; 65],
    pub policy: Vec<u8>,
}

/// `deposit(address,uint64)` — value-bound credit to the paymaster contract.
pub fn paymaster_deposit_selector() -> [u8; 4] {
    method_selector(
        "deposit",
        &[
            AbiParam::new("agent", AbiType::Address),
            AbiParam::new("amount", AbiType::Uint(64)),
        ],
    )
}

/// `withdraw(address,uint64)` — agent-authorized debit from the contract.
pub fn paymaster_withdraw_selector() -> [u8; 4] {
    method_selector(
        "withdraw",
        &[
            AbiParam::new("agent", AbiType::Address),
            AbiParam::new("amount", AbiType::Uint(64)),
        ],
    )
}

/// `postOp(bytes,uint64,uint64)` — same-block gas-actual settlement.
pub fn post_op_selector() -> [u8; 4] {
    method_selector(
        "postOp",
        &[
            AbiParam::new("op", AbiType::Bytes),
            AbiParam::new("declared", AbiType::Uint(64)),
            AbiParam::new("actual", AbiType::Uint(64)),
        ],
    )
}

/// Canonical sponsor payload: u32 BE address length + address + version byte +
/// u64 BE height window + 65-byte recoverable secp256k1 signature + bounded
/// policy bytes.
pub fn encode_paymaster_data(
    address: &str,
    window: u64,
    signature: [u8; 65],
    policy: &[u8],
) -> Result<Vec<u8>, PaymasterError> {
    let addr = address.as_bytes();
    if addr.is_empty() || addr.len() > 80 {
        return Err(PaymasterError::Truncated);
    }
    let len = 4 + addr.len() + 1 + 8 + 65 + policy.len();
    if len > MAX_USER_OP_PAYMASTER_DATA {
        return Err(PaymasterError::HookTooLarge {
            got: len,
            limit: MAX_USER_OP_PAYMASTER_DATA,
        });
    }
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&(addr.len() as u32).to_be_bytes());
    out.extend_from_slice(addr);
    out.push(PAYMASTER_HOOK_FORMAT_VERSION);
    out.extend_from_slice(&window.to_be_bytes());
    out.extend_from_slice(&signature);
    out.extend_from_slice(policy);
    Ok(out)
}

/// Strict decoder of the sponsor payload (fail-closed on version, truncation
/// and trailing policy bytes beyond the codec cap).
pub fn parse_paymaster_data(data: &[u8]) -> Result<PaymasterSponsor, PaymasterError> {
    if data.len() < 4 {
        return Err(PaymasterError::Truncated);
    }
    let addr_len = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if addr_len == 0 || addr_len > 80 {
        return Err(PaymasterError::Truncated);
    }
    let mut cursor = 4 + addr_len;
    if data.len() < cursor + 1 + 8 + 65 {
        return Err(PaymasterError::Truncated);
    }
    let address = std::str::from_utf8(&data[4..cursor])
        .map_err(|_| PaymasterError::Truncated)?
        .to_string();
    let version = data[cursor];
    cursor += 1;
    if version != PAYMASTER_HOOK_FORMAT_VERSION {
        return Err(PaymasterError::VersionUnsupported {
            got: version,
            expected: PAYMASTER_HOOK_FORMAT_VERSION,
        });
    }
    let mut window_bytes = [0u8; 8];
    window_bytes.copy_from_slice(&data[cursor..cursor + 8]);
    cursor += 8;
    let window = u64::from_be_bytes(window_bytes);
    let mut signature = [0u8; 65];
    signature.copy_from_slice(&data[cursor..cursor + 65]);
    cursor += 65;
    let policy = data[cursor..].to_vec();
    if data.len() > MAX_USER_OP_PAYMASTER_DATA {
        return Err(PaymasterError::HookTooLarge {
            got: data.len(),
            limit: MAX_USER_OP_PAYMASTER_DATA,
        });
    }
    Ok(PaymasterSponsor {
        address,
        window,
        signature,
        policy,
    })
}

/// Paymaster signature preimage: `blake3(user_op_hash || agent || window_be)`.
/// Pure, deterministic and bound to the UserOp, agent and height window so a
/// sponsor signature cannot be replayed on another op or window.
pub fn sponsor_signing_bytes(user_op_hash: &[u8; 32], agent: &str, window: u64) -> [u8; 32] {
    let mut input = Vec::with_capacity(32 + agent.len() + 8);
    input.extend_from_slice(user_op_hash);
    input.extend_from_slice(agent.as_bytes());
    input.extend_from_slice(&window.to_be_bytes());
    *blake3::hash(&input).as_bytes()
}

/// Verify a sponsor signature by recovering its secp256k1 pubkey and encoding
/// the paymaster address for `chain_id` (the same identity rule as ADR-0028).
pub fn verify_sponsor_signature(
    sponsor: &PaymasterSponsor,
    user_op_hash: &[u8; 32],
    agent: &str,
    chain_id: u32,
) -> bool {
    let message = sponsor_signing_bytes(user_op_hash, agent, sponsor.window);
    let Ok(public) = recover_pubkey_from_sig(&sponsor.signature, &message) else {
        return false;
    };
    crate::address::encode_address(&public, chain_id)
        .is_ok_and(|address| address == sponsor.address)
}

/// Deterministic height-window index (`height / max(1, window_blocks)`).
pub fn quota_window(height: u64, window_blocks: u64) -> u64 {
    height / window_blocks.max(1)
}

/// Pure policy check: whitelist, allowed method selector and max declared gas.
pub fn sponsor_policy_allowed(
    whitelist: &[String],
    allowed_methods: &[[u8; 4]],
    method: &[u8; 4],
    declared_gas: u64,
    max_gas: u64,
    agent: &str,
) -> Result<(), PaymasterError> {
    if !whitelist.iter().any(|candidate| candidate == agent) {
        return Err(PaymasterError::NotWhitelisted {
            agent: agent.to_string(),
        });
    }
    if !allowed_methods.is_empty() && !allowed_methods.iter().any(|allowed| allowed == method) {
        return Err(PaymasterError::MethodDenied);
    }
    if declared_gas > max_gas {
        return Err(PaymasterError::GasTooHigh {
            gas: declared_gas,
            limit: max_gas,
        });
    }
    Ok(())
}

/// Pure quota check against a persisted per-window counter.
pub fn sponsor_quota_allowed(used: u64, limit: u64, window: u64) -> Result<(), PaymasterError> {
    if used >= limit {
        return Err(PaymasterError::QuotaExhausted {
            used,
            limit,
            window,
        });
    }
    Ok(())
}

/// Result of a deterministic `postOp` gas-actual settlement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PostOpSettlement {
    pub refund: u64,
    pub debit: u64,
    pub deposit_after: u64,
}

/// Settle `declared` vs `actual` gas at a fixed gas price against the on-chain
/// deposit. Overestimate credits the deposit, underestimation debits it; an
/// underfunded debit or a post-settlement deposit below `floor` fails closed.
pub fn post_op_settle(
    deposit: u64,
    declared_gas: u64,
    actual_gas: u64,
    gas_price: u64,
    floor: u64,
) -> Result<PostOpSettlement, PaymasterError> {
    let (refund, debit) = if declared_gas > actual_gas {
        ((declared_gas - actual_gas).saturating_mul(gas_price), 0)
    } else {
        (0, (actual_gas - declared_gas).saturating_mul(gas_price))
    };
    if debit > deposit {
        return Err(PaymasterError::Insolvent {
            deposit,
            required: debit,
        });
    }
    let deposit_after = deposit.saturating_add(refund).saturating_sub(debit);
    if deposit_after < floor {
        return Err(PaymasterError::BelowFloor {
            deposit: deposit_after,
            floor,
        });
    }
    Ok(PostOpSettlement {
        refund,
        debit,
        deposit_after,
    })
}

pub fn user_op_hash(op: &UserOperation) -> [u8; 32] {
    let bytes = encode_user_op(op).unwrap_or_default();
    *blake3::hash(&bytes).as_bytes()
}

fn write_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn read_bytes(input: &mut &[u8]) -> Result<Vec<u8>, UserOpError> {
    if input.len() < 4 {
        return Err(UserOpError::Truncated);
    }
    let (len_bytes, rest) = input.split_at(4);
    *input = rest;
    let len = u32::from_be_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]) as usize;
    if len > 16 * 1024 * 1024 {
        return Err(UserOpError::AbsurdLength);
    }
    if input.len() < len {
        return Err(UserOpError::Truncated);
    }
    let (value, rest) = input.split_at(len);
    *input = rest;
    Ok(value.to_vec())
}

fn read_u64(input: &mut &[u8]) -> Result<u64, UserOpError> {
    if input.len() < 8 {
        return Err(UserOpError::Truncated);
    }
    let (bytes, rest) = input.split_at(8);
    *input = rest;
    let mut value = [0u8; 8];
    value.copy_from_slice(bytes);
    Ok(u64::from_be_bytes(value))
}

/// Canonical binary encoding: version byte + BE scalars + length-prefixed
/// byte strings in the canonical field order.
pub fn encode_user_op(op: &UserOperation) -> Result<Vec<u8>, UserOpError> {
    check_sizes(op)?;
    let mut out = Vec::with_capacity(96 + op.init_code.len() + op.call_data.len());
    out.push(USER_OP_FORMAT_VERSION);
    write_bytes(&mut out, op.sender.as_bytes());
    out.extend_from_slice(&op.nonce.to_be_bytes());
    write_bytes(&mut out, &op.init_code);
    write_bytes(&mut out, &op.call_data);
    out.extend_from_slice(&op.gas_limits.validation.to_be_bytes());
    out.extend_from_slice(&op.gas_limits.execution.to_be_bytes());
    out.extend_from_slice(&op.max_fee_per_gas.to_be_bytes());
    out.extend_from_slice(&op.max_priority_fee_per_gas.to_be_bytes());
    write_bytes(&mut out, &op.paymaster_and_data);
    write_bytes(&mut out, &op.signature);
    Ok(out)
}

/// Strict decode: rejects wrong version, truncation, absurd lengths and
/// trailing bytes before allocating anything large.
pub fn decode_user_op(bytes: &[u8]) -> Result<UserOperation, UserOpError> {
    let mut input = bytes;
    let op = decode_user_op_inner(&mut input)?;
    if !input.is_empty() {
        return Err(UserOpError::TrailingBytes);
    }
    Ok(op)
}

/// Decode one op, advancing `input` past its canonical bytes. Used by the
/// bundle decoder where several ops share one buffer.
fn decode_user_op_inner(input: &mut &[u8]) -> Result<UserOperation, UserOpError> {
    if input.is_empty() {
        return Err(UserOpError::Truncated);
    }
    let (version, rest) = input.split_at(1);
    *input = rest;
    if version[0] != USER_OP_FORMAT_VERSION {
        return Err(UserOpError::VersionUnsupported { got: version[0] });
    }
    let sender_bytes = read_bytes(input)?;
    let sender = String::from_utf8(sender_bytes).map_err(|_| UserOpError::AbsurdLength)?;
    let nonce = read_u64(input)?;
    let init_code = read_bytes(input)?;
    let call_data = read_bytes(input)?;
    let validation = read_u64(input)?;
    let execution = read_u64(input)?;
    let max_fee_per_gas = read_u64(input)?;
    let max_priority_fee_per_gas = read_u64(input)?;
    let paymaster_and_data = read_bytes(input)?;
    let signature = read_bytes(input)?;
    let op = UserOperation {
        sender,
        nonce,
        init_code,
        call_data,
        gas_limits: UserGasLimits {
            validation,
            execution,
        },
        max_fee_per_gas,
        max_priority_fee_per_gas,
        paymaster_and_data,
        signature,
    };
    check_sizes(&op)?;
    Ok(op)
}

fn check_sizes(op: &UserOperation) -> Result<(), UserOpError> {
    if op.sender.is_empty() {
        return Err(UserOpError::EmptySender);
    }
    if op.init_code.len() > MAX_USER_OP_INIT_CODE {
        return Err(UserOpError::InitCodeTooLarge {
            got: op.init_code.len(),
            limit: MAX_USER_OP_INIT_CODE,
        });
    }
    if op.call_data.len() > MAX_USER_OP_CALL_DATA {
        return Err(UserOpError::CallDataTooLarge {
            got: op.call_data.len(),
            limit: MAX_USER_OP_CALL_DATA,
        });
    }
    if op.paymaster_and_data.len() > MAX_USER_OP_PAYMASTER_DATA {
        return Err(UserOpError::PaymasterDataTooLarge {
            got: op.paymaster_and_data.len(),
            limit: MAX_USER_OP_PAYMASTER_DATA,
        });
    }
    if op.signature.len() > MAX_USER_OP_SIGNATURE {
        return Err(UserOpError::SignatureTooLarge {
            got: op.signature.len(),
            limit: MAX_USER_OP_SIGNATURE,
        });
    }
    Ok(())
}

/// Pure admission rules shared by the pool, bundler and RPC.
///
/// `deposit` is the paymaster's recorded deposit (`0` when the op has no
/// paymaster). Solvency is checked BEFORE inclusion — candidate invariant #33.
pub fn validate_user_op_admission(
    op: &UserOperation,
    base_fee: u64,
    fee_active: bool,
    deposit: u64,
) -> Result<(), UserOpError> {
    check_sizes(op)?;
    if op.gas_limits.validation > VALIDATE_USER_OP_GAS_LIMIT {
        return Err(UserOpError::ValidationGasTooLarge {
            got: op.gas_limits.validation,
            limit: VALIDATE_USER_OP_GAS_LIMIT,
        });
    }
    if op.gas_limits.execution > BLOCK_GAS_LIMIT {
        return Err(UserOpError::ExecutionGasTooLarge {
            got: op.gas_limits.execution,
            limit: BLOCK_GAS_LIMIT,
        });
    }
    if op.gas_limits.total() > BLOCK_GAS_LIMIT {
        return Err(UserOpError::BundleGasTooLarge {
            got: op.gas_limits.total(),
            limit: BLOCK_GAS_LIMIT,
        });
    }
    if !op.paymaster_and_data.is_empty() && deposit < op.gas_limits.total() {
        return Err(UserOpError::PaymasterInsolvent {
            deposit,
            required: op.gas_limits.total(),
        });
    }
    // Reuse the ADR-0039 rules: priority <= max, and max >= base fee when the
    // fee market is active. `UserOperation` carries the same two fee fields.
    if op.max_priority_fee_per_gas > op.max_fee_per_gas {
        return Err(UserOpError::FeeFields(
            "priority fee exceeds max fee".to_string(),
        ));
    }
    if fee_active && op.max_fee_per_gas < base_fee {
        return Err(UserOpError::FeeFields(format!(
            "max fee {} below base fee {}",
            op.max_fee_per_gas, base_fee
        )));
    }
    Ok(())
}

/// Canonical bundle calldata for a `Transaction::Call` to `0x08`:
/// selector + u32 count + one canonical UserOp per entry.
pub fn encode_bundle(ops: &[UserOperation]) -> Result<Vec<u8>, UserOpError> {
    if ops.len() > MAX_BUNDLE_OPS {
        return Err(UserOpError::BundleTooLarge {
            got: ops.len(),
            limit: MAX_BUNDLE_OPS,
        });
    }
    let mut total_gas = 0u64;
    let mut out = entry_point_selector().to_vec();
    out.extend_from_slice(&(ops.len() as u32).to_be_bytes());
    for op in ops {
        total_gas = total_gas.saturating_add(op.gas_limits.total());
        out.extend_from_slice(&encode_user_op(op)?);
    }
    if total_gas > BLOCK_GAS_LIMIT {
        return Err(UserOpError::BundleGasTooLarge {
            got: total_gas,
            limit: BLOCK_GAS_LIMIT,
        });
    }
    Ok(out)
}

/// Decode bundle calldata; the selector is checked before any allocation.
pub fn decode_bundle(bytes: &[u8]) -> Result<Vec<UserOperation>, UserOpError> {
    if bytes.len() < 8 {
        return Err(UserOpError::Truncated);
    }
    if bytes[..4] != entry_point_selector() {
        return Err(UserOpError::FeeFields(
            "bad EntryPoint selector".to_string(),
        ));
    }
    let count = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if count > MAX_BUNDLE_OPS {
        return Err(UserOpError::BundleTooLarge {
            got: count,
            limit: MAX_BUNDLE_OPS,
        });
    }
    let mut input = &bytes[8..];
    let mut ops = Vec::with_capacity(count);
    for _ in 0..count {
        let start = input.len();
        let op = decode_user_op_inner(&mut input)?;
        if input.len() == start {
            return Err(UserOpError::Truncated);
        }
        ops.push(op);
    }
    if !input.is_empty() {
        return Err(UserOpError::TrailingBytes);
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_op() -> UserOperation {
        UserOperation {
            sender: "sc1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq".to_string(),
            nonce: 7,
            init_code: vec![1, 2, 3],
            call_data: vec![9, 8, 7],
            gas_limits: UserGasLimits {
                validation: 50_000,
                execution: 100_000,
            },
            max_fee_per_gas: 1_000,
            max_priority_fee_per_gas: 200,
            paymaster_and_data: Vec::new(),
            signature: vec![0xaa; 64],
        }
    }

    #[test]
    fn user_op_codec_round_trips_and_is_versioned() {
        let op = sample_op();
        let bytes = encode_user_op(&op).unwrap();
        assert_eq!(bytes[0], USER_OP_FORMAT_VERSION);
        assert_eq!(decode_user_op(&bytes).unwrap(), op);
        let mut bad = bytes.clone();
        bad[0] = 99;
        assert_eq!(
            decode_user_op(&bad),
            Err(UserOpError::VersionUnsupported { got: 99 })
        );
        assert_eq!(
            decode_user_op(&bytes[..bytes.len() - 1]),
            Err(UserOpError::Truncated)
        );
        let mut trailing = bytes;
        trailing.push(0);
        assert_eq!(decode_user_op(&trailing), Err(UserOpError::TrailingBytes));
    }

    #[test]
    fn solvency_and_validation_gas_are_enforced() {
        let mut op = sample_op();
        assert!(validate_user_op_admission(&op, 1, true, 0).is_ok());
        op.paymaster_and_data = vec![0x01];
        assert_eq!(
            validate_user_op_admission(&op, 1, true, 0),
            Err(UserOpError::PaymasterInsolvent {
                deposit: 0,
                required: 150_000,
            })
        );
        assert!(validate_user_op_admission(&op, 1, true, 150_000).is_ok());
        op.gas_limits.validation = VALIDATE_USER_OP_GAS_LIMIT + 1;
        assert_eq!(
            validate_user_op_admission(&op, 1, true, u64::MAX),
            Err(UserOpError::ValidationGasTooLarge {
                got: VALIDATE_USER_OP_GAS_LIMIT + 1,
                limit: VALIDATE_USER_OP_GAS_LIMIT,
            })
        );
    }

    #[test]
    fn bundle_codec_is_deterministic_and_bounded() {
        let ops = vec![sample_op(), sample_op()];
        let bundle = encode_bundle(&ops).unwrap();
        assert_eq!(decode_bundle(&bundle).unwrap(), ops);
        assert_eq!(bundle, encode_bundle(&ops).unwrap());
        assert!(decode_bundle(&[0u8; 4]).is_err());
    }

    #[test]
    fn selectors_are_stable() {
        assert_eq!(entry_point_selector().len(), 4);
        assert_ne!(entry_point_selector(), validate_user_op_selector());
    }

    #[test]
    fn session_key_ttl_is_height_based() {
        assert!(session_key_in_scope(
            "a",
            &[1, 2, 3, 4],
            "a",
            &[1, 2, 3, 4],
            10,
            10
        ));
        assert!(!session_key_in_scope(
            "a",
            &[1, 2, 3, 4],
            "a",
            &[1, 2, 3, 4],
            11,
            10
        ));
        assert!(!session_key_in_scope(
            "b",
            &[1, 2, 3, 4],
            "a",
            &[1, 2, 3, 4],
            9,
            10
        ));
    }

    #[test]
    fn social_recovery_counts_distinct_valid_guardians() {
        use secp256k1::{ecdsa::RecoverableSignature, Message, PublicKey, Secp256k1, SecretKey};

        let secp = Secp256k1::new();
        let keys: Vec<_> = [0x11u8, 0x22, 0x33]
            .iter()
            .map(|b| SecretKey::from_slice(&[*b; 32]).unwrap())
            .collect();
        let guardians: Vec<String> = keys
            .iter()
            .map(|key| {
                crate::address::encode_address(
                    &PublicKey::from_secret_key(&secp, key),
                    crate::consensus::CHAIN_ID_REGTEST,
                )
                .unwrap()
            })
            .collect();
        let message = b"social recovery op hash";
        let digest = blake3::hash(message);
        let sign = |key: &SecretKey| {
            let msg = Message::from_digest_slice(digest.as_bytes()).unwrap();
            let sig: RecoverableSignature = secp.sign_ecdsa_recoverable(&msg, key);
            let (id, bytes) = sig.serialize_compact();
            let mut out = bytes.to_vec();
            out.push(id.to_i32() as u8);
            out
        };
        let approvals = vec![
            (guardians[0].clone(), sign(&keys[0])),
            (guardians[1].clone(), sign(&keys[1])),
            (guardians[0].clone(), sign(&keys[0])),
        ];
        assert!(social_recovery_approved(
            &guardians,
            2,
            &approvals,
            message,
            crate::consensus::CHAIN_ID_REGTEST
        ));
        assert!(!social_recovery_approved(
            &guardians,
            3,
            &approvals,
            message,
            crate::consensus::CHAIN_ID_REGTEST
        ));
    }

    #[test]
    fn paymaster_sponsor_codec_round_trips_and_is_versioned() {
        let sponsor = PaymasterSponsor {
            address: "rsc1paymaster".to_string(),
            window: 42,
            signature: [7u8; 65],
            policy: vec![1, 2, 3],
        };
        let bytes = encode_paymaster_data(
            &sponsor.address,
            sponsor.window,
            sponsor.signature,
            &sponsor.policy,
        )
        .unwrap();
        assert_eq!(parse_paymaster_data(&bytes).unwrap(), sponsor);
        assert_eq!(
            paymaster_address(&UserOperation {
                sender: "a".into(),
                nonce: 0,
                init_code: Vec::new(),
                call_data: Vec::new(),
                gas_limits: UserGasLimits {
                    validation: 1,
                    execution: 1,
                },
                max_fee_per_gas: 1,
                max_priority_fee_per_gas: 1,
                paymaster_and_data: bytes.clone(),
                signature: Vec::new(),
            }),
            Some("rsc1paymaster".to_string())
        );
        let mut forged = bytes.clone();
        forged[4 + "rsc1paymaster".len()] = 9;
        assert!(matches!(
            parse_paymaster_data(&forged),
            Err(PaymasterError::VersionUnsupported { .. })
        ));
        assert!(parse_paymaster_data(&bytes[..10]).is_err());
    }

    #[test]
    fn sponsor_signature_is_bound_to_op_agent_and_window() {
        use secp256k1::{ecdsa::RecoverableSignature, Message, Secp256k1, SecretKey};

        let secp = Secp256k1::new();
        let key = SecretKey::from_slice(&[0x5a; 32]).unwrap();
        let address = crate::address::encode_address(
            &secp256k1::PublicKey::from_secret_key(&secp, &key),
            crate::consensus::CHAIN_ID_REGTEST,
        )
        .unwrap();
        let op_hash = [0x11u8; 32];
        let agent = "rsc1agent";
        let window = 4;
        let preimage = sponsor_signing_bytes(&op_hash, agent, window);
        let digest = blake3::hash(&preimage);
        let sig: RecoverableSignature = secp.sign_ecdsa_recoverable(
            &Message::from_digest_slice(digest.as_bytes()).unwrap(),
            &key,
        );
        let (id, compact) = sig.serialize_compact();
        let mut signature = [0u8; 65];
        signature[..64].copy_from_slice(&compact);
        signature[64] = id.to_i32() as u8;
        let sponsor = PaymasterSponsor {
            address: address.clone(),
            window,
            signature,
            policy: Vec::new(),
        };
        let chain = crate::consensus::CHAIN_ID_REGTEST;
        assert!(verify_sponsor_signature(&sponsor, &op_hash, agent, chain));
        assert!(!verify_sponsor_signature(
            &sponsor,
            &[0x22u8; 32],
            agent,
            chain
        ));
        assert!(!verify_sponsor_signature(
            &sponsor,
            &op_hash,
            "other-agent",
            chain
        ));
    }

    #[test]
    fn post_op_settlement_is_deterministic_and_fail_closed() {
        let over = post_op_settle(1000, 100, 60, 3, 100).unwrap();
        assert_eq!(
            (over.refund, over.debit, over.deposit_after),
            (120, 0, 1120)
        );
        let under = post_op_settle(1000, 60, 100, 3, 100).unwrap();
        assert_eq!(
            (under.refund, under.debit, under.deposit_after),
            (0, 120, 880)
        );
        assert!(matches!(
            post_op_settle(10, 60, 100, 3, 100),
            Err(PaymasterError::Insolvent { .. })
        ));
        assert!(matches!(
            post_op_settle(130, 60, 100, 3, 100),
            Err(PaymasterError::BelowFloor { .. })
        ));
        assert_eq!(post_op_settle(1000, 100, 60, 3, 100).unwrap(), over);
    }

    #[test]
    fn policy_and_quota_are_pure_height_based() {
        let whitelist = vec!["agent-a".to_string()];
        let allowed = [[1u8, 2, 3, 4]];
        assert!(
            sponsor_policy_allowed(&whitelist, &allowed, &[1, 2, 3, 4], 1000, 2000, "agent-a")
                .is_ok()
        );
        assert!(matches!(
            sponsor_policy_allowed(&whitelist, &allowed, &[9, 9, 9, 9], 1000, 2000, "agent-a"),
            Err(PaymasterError::MethodDenied)
        ));
        assert!(matches!(
            sponsor_policy_allowed(&whitelist, &allowed, &[1, 2, 3, 4], 3000, 2000, "agent-a"),
            Err(PaymasterError::GasTooHigh { .. })
        ));
        assert!(sponsor_quota_allowed(9, 10, 3).is_ok());
        assert!(matches!(
            sponsor_quota_allowed(10, 10, 3),
            Err(PaymasterError::QuotaExhausted { window: 3, .. })
        ));
        assert_eq!(quota_window(4032, 2016), 2);
        assert_eq!(quota_window(4032, 0), 4032);
    }
}
