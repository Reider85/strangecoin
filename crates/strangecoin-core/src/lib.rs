pub mod aa;
pub mod abi;
pub mod address;
pub mod batch;
pub mod chain_selector;
pub mod consensus;
pub mod economics;
pub mod error;
/// EscrowVault calldata codec (AI-P03, ADR-0030) — shared by the ACP
/// handler, the WAT contract example and tests (see the module docs).
pub mod escrow;
pub mod governance;
pub mod mempool;
pub mod serialize;
pub mod state;
pub mod types;
pub mod vm;

pub use aa::{
    decode_bundle, decode_user_op, encode_bundle, encode_paymaster_data, encode_user_op,
    entry_point_selector, parse_paymaster_data, paymaster_address, paymaster_deposit_selector,
    paymaster_withdraw_selector, post_op_selector, post_op_settle, quota_window,
    session_key_in_scope, social_recovery_approved, sponsor_policy_allowed, sponsor_quota_allowed,
    sponsor_signing_bytes, user_op_hash, validate_user_op_admission, validate_user_op_selector,
    verify_sponsor_signature, PaymasterError, PaymasterSponsor, PostOpSettlement, UserGasLimits,
    UserOpError, UserOperation, ACCOUNT_ABSTRACTION_CONSENSUS_VERSION, DEFAULT_QUOTA_WINDOW_BLOCKS,
    ENTRY_POINT_BASE_GAS, PAYMASTER_DEPOSIT_FLOOR, PAYMASTER_HOOK_FORMAT_VERSION,
    PAYMASTER_HOOK_GAS_LIMIT, USER_OP_FORMAT_VERSION, VALIDATE_USER_OP_GAS_LIMIT,
};
pub use chain_selector::{ChainInfo, ChainSelector};
pub use economics::staking::{
    apply_deposit, apply_withdrawal, deposit_of, is_stake_account, stake_account_key,
    validate_deposit_amount, validate_deposit_tx, validate_validator, validator_set, Deposit,
    SlashingCondition, ValidatorSet, WithdrawalIntent, MAX_STAKE_FRACTION_DEN,
    MAX_STAKE_FRACTION_NUM, MIN_STAKE_ATOMIC, SC_ATOMIC_UNITS, STAKE_ACCOUNT_PREFIX,
    STAKING_CONSENSUS_VERSION,
};
pub use error::CoreError;
pub use serialize::{
    compute_receipts_root, compute_tx_root, decode_account, encode_account, merkle_root,
    serialize_receipt, ACCOUNT_FORMAT_VERSION,
};
pub use state::witness::{
    build_witness, build_witness_v2, deserialize_state_witness, deserialize_state_witness_v2,
    serialize_state_witness, serialize_state_witness_v2, verify_block_stateless,
    verify_block_stateless_with_vm, witness_format_version, AccountProof, StateWitness,
    StateWitnessV2, StorageProof, WITNESS_FORMAT_VERSION, WITNESS_FORMAT_VERSION_V2,
};
pub use state::{
    apply_block, apply_block_with_vm, compute_state_root, contract_storage_root, prove_receipt,
    prove_storage, receipts_root, receipts_subroot, root_after, root_after_with_vm, unapply_block,
    verify_receipt_proof, verify_storage_proof, ContractStorage, ContractStorageMap,
    ContractStorageOverlay, SharedContractStorage, State,
};
pub use types::{
    Account, AccountState, Block, BlockHeader, CallTx, ChainSnapshot, ContractAccount, CreateTx,
    EoaAccount, RevealTx, SealedOpen, SealedTx, Transaction, TransferTx, ValidatorDepositTx,
};
pub use vm::{
    BlockContext, ExecutionContext, ExecutionResult, GasCounter, Log, Opcode, Receipt, TxStatus,
    ValueTransfer, VmError, VmExecutor,
};
