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
    decode_bundle, decode_user_op, encode_bundle, encode_user_op, entry_point_selector,
    paymaster_address, session_key_in_scope, social_recovery_approved, user_op_hash,
    validate_user_op_admission, validate_user_op_selector, UserGasLimits, UserOpError,
    UserOperation, ACCOUNT_ABSTRACTION_CONSENSUS_VERSION, ENTRY_POINT_BASE_GAS,
    USER_OP_FORMAT_VERSION, VALIDATE_USER_OP_GAS_LIMIT,
};
pub use chain_selector::{ChainInfo, ChainSelector};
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
    EoaAccount, RevealTx, SealedOpen, SealedTx, Transaction, TransferTx,
};
pub use vm::{
    BlockContext, ExecutionContext, ExecutionResult, GasCounter, Log, Opcode, Receipt, TxStatus,
    ValueTransfer, VmError, VmExecutor,
};
