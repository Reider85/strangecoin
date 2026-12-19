use crate::abi::AbiParam;
use crate::consensus::U256;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Block {
    pub index: u64,
    pub timestamp: u64,
    pub transactions: Vec<Transaction>,
    pub previous_hash: String,
    pub hash: String,
    pub nonce: u64,
    pub target: String,
    #[serde(default)]
    pub consensus_version: u32,
    #[serde(default)]
    pub state_root: [u8; 32],
    #[serde(default)]
    pub tx_root: [u8; 32],
    /// SMT commitment over the block's receipts (S1.5-FBP07, ADR-0016):
    /// `state::receipts_root(receipts)`. `[0u8; 32]` in genesis blocks only.
    #[serde(default)]
    pub receipts_root: [u8; 32],
    /// On-chain SCIP support bits (S5-core-P01, ADR-0037). Bit `n` signals
    /// support for SCIP-`n`; bit 0 is reserved. Part of the canonical header
    /// encoding since `FORMAT_VERSION = 8`.
    #[serde(default)]
    pub scip_signals: u64,
    /// EIP-1559 base fee for this block (S5-core-P03, ADR-0039, SCIP-0003).
    /// Appended after `scip_signals` since `FORMAT_VERSION = 9`. The header
    /// commits to it; `validate_block_fees` checks it against `next_base_fee`.
    #[serde(default)]
    pub base_fee_per_gas: u64,
}

/// The header half of a [`Block`]: everything the canonical header encoding
/// (and therefore the PoW hash) commits to, minus the transaction bodies.
///
/// `hash` is derived — the wire encoding excludes it and the decoder
/// recomputes it — so a peer cannot lie about a header's identity.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BlockHeader {
    pub index: u64,
    pub timestamp: u64,
    pub previous_hash: String,
    pub hash: String,
    pub nonce: u64,
    pub target: String,
    pub consensus_version: u32,
    pub state_root: [u8; 32],
    pub tx_root: [u8; 32],
    /// SMT commitment over the block's receipts (S1.5-FBP07, ADR-0016).
    /// `[0u8; 32]` tolerated for `index == 0` only (genesis).
    pub receipts_root: [u8; 32],
    /// On-chain SCIP support bitmask (S5-core-P01, ADR-0037). Bit `n` =
    /// support for SCIP-`n` (1..=63); bit 0 unused.
    pub scip_signals: u64,
    /// EIP-1559 base fee committed by this header (`FORMAT_VERSION = 9`).
    pub base_fee_per_gas: u64,
}

impl Block {
    /// Header view of this block (fields only, transactions dropped).
    pub fn header(&self) -> BlockHeader {
        BlockHeader {
            index: self.index,
            timestamp: self.timestamp,
            previous_hash: self.previous_hash.clone(),
            hash: self.hash.clone(),
            nonce: self.nonce,
            target: self.target.clone(),
            consensus_version: self.consensus_version,
            state_root: self.state_root,
            tx_root: self.tx_root,
            receipts_root: self.receipts_root,
            scip_signals: self.scip_signals,
            base_fee_per_gas: self.base_fee_per_gas,
        }
    }

    /// Recover a full block from a header plus its transaction bodies.
    pub fn from_header(header: BlockHeader, transactions: Vec<Transaction>) -> Self {
        Block {
            index: header.index,
            timestamp: header.timestamp,
            transactions,
            previous_hash: header.previous_hash,
            hash: header.hash,
            nonce: header.nonce,
            target: header.target,
            consensus_version: header.consensus_version,
            state_root: header.state_root,
            tx_root: header.tx_root,
            receipts_root: header.receipts_root,
            scip_signals: header.scip_signals,
            base_fee_per_gas: header.base_fee_per_gas,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct EoaAccount {
    pub balance: u64,
    pub nonce: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContractAccount {
    pub code_hash: [u8; 32],
    pub storage_root: [u8; 32],
    pub nonce: u64,
    pub balance: u64,
}

/// Account model (S1.5-P07): an EOA is controlled by a secp256k1 keypair and
/// carries only `balance`/`nonce`; a contract account additionally commits to
/// its code (`code_hash`) and the root of its storage subtree
/// (`storage_root` — an SMT root scoped to the contract, not the global
/// block state root).
///
/// Serde stays compatible with the Stage 0/1 flat `{balance, nonce}` JSON:
/// an EOA serializes to that exact shape; a contract adds `code_hash` and
/// `storage_root` keys. Deserialization accepts the flat form (→ Eoa) and
/// the contract form (any of the two extra keys present).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Account {
    Eoa(EoaAccount),
    Contract(ContractAccount),
}

/// Backward-compatible name for the pre-Stage-1.5 two-field account. Type
/// name usages keep compiling; struct literals and field accesses migrate to
/// [`Account`] constructors and accessors.
pub type AccountState = Account;

#[derive(Serialize, Deserialize)]
struct AccountFlat {
    #[serde(default)]
    balance: u64,
    #[serde(default)]
    nonce: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code_hash: Option<[u8; 32]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storage_root: Option<[u8; 32]>,
}

impl Serialize for Account {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Account::Eoa(eoa) => AccountFlat {
                balance: eoa.balance,
                nonce: eoa.nonce,
                code_hash: None,
                storage_root: None,
            }
            .serialize(serializer),
            Account::Contract(contract) => AccountFlat {
                balance: contract.balance,
                nonce: contract.nonce,
                code_hash: Some(contract.code_hash),
                storage_root: Some(contract.storage_root),
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Account {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let flat = AccountFlat::deserialize(deserializer)?;
        match (flat.code_hash, flat.storage_root) {
            (None, None) => Ok(Account::Eoa(EoaAccount {
                balance: flat.balance,
                nonce: flat.nonce,
            })),
            (Some(code_hash), storage_root) => Ok(Account::Contract(ContractAccount {
                code_hash,
                storage_root: storage_root.unwrap_or([0u8; 32]),
                nonce: flat.nonce,
                balance: flat.balance,
            })),
            (None, Some(_)) => Err(serde::de::Error::custom(
                "storage_root without code_hash is not a valid account",
            )),
        }
    }
}

impl Default for Account {
    fn default() -> Self {
        Account::Eoa(EoaAccount {
            balance: 0,
            nonce: 0,
        })
    }
}

impl Account {
    pub fn eoa(balance: u64, nonce: u64) -> Self {
        Account::Eoa(EoaAccount { balance, nonce })
    }

    pub fn contract(code_hash: [u8; 32], storage_root: [u8; 32]) -> Self {
        Account::Contract(ContractAccount {
            code_hash,
            storage_root,
            nonce: 0,
            balance: 0,
        })
    }

    pub fn balance(&self) -> u64 {
        match self {
            Account::Eoa(account) => account.balance,
            Account::Contract(account) => account.balance,
        }
    }

    pub fn nonce(&self) -> u64 {
        match self {
            Account::Eoa(account) => account.nonce,
            Account::Contract(account) => account.nonce,
        }
    }

    pub fn set_balance(&mut self, balance: u64) {
        match self {
            Account::Eoa(account) => account.balance = balance,
            Account::Contract(account) => account.balance = balance,
        }
    }

    pub fn set_nonce(&mut self, nonce: u64) {
        match self {
            Account::Eoa(account) => account.nonce = nonce,
            Account::Contract(account) => account.nonce = nonce,
        }
    }

    pub fn is_contract(&self) -> bool {
        matches!(self, Account::Contract(_))
    }

    pub fn as_contract(&self) -> Option<&ContractAccount> {
        match self {
            Account::Contract(account) => Some(account),
            Account::Eoa(_) => None,
        }
    }

    /// An account carries no information iff it is absent from the state: an
    /// EOA with neither balance nor nonce, or a phantom contract record with
    /// an all-zero shape (a deployed contract always has a nonzero
    /// `code_hash`). Contract accounts are never pruned on zero balance.
    pub fn is_empty(&self) -> bool {
        match self {
            Account::Eoa(account) => account.balance == 0 && account.nonce == 0,
            Account::Contract(account) => {
                account.balance == 0
                    && account.nonce == 0
                    && account.code_hash == [0u8; 32]
                    && account.storage_root == [0u8; 32]
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TransferTx {
    #[serde(rename = "sender", default)]
    pub from: String,
    #[serde(rename = "receiver", default)]
    pub to: String,
    pub amount: u64,
    /// EIP-1559 fee cap (S5-core-P03). Replaces the Stage 4 flat `fee`.
    #[serde(default)]
    pub max_fee_per_gas: u64,
    /// EIP-1559 priority tip (S5-core-P03). Must be <= `max_fee_per_gas`.
    #[serde(default)]
    pub max_priority_fee_per_gas: u64,
    #[serde(default)]
    pub nonce: u64,
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub signature: Vec<u8>,
    #[serde(default)]
    pub is_coinbase: bool,
}

/// S5-core-P07 (ADR-0042 / SCIP-0007): consensus bookkeeping transaction that
/// records a validator deposit. Gas-free; its amount moves from `from` into the
/// domain-separated synthetic account `stake/<validator>` in `State.balances`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ValidatorDepositTx {
    #[serde(rename = "sender", default)]
    pub from: String,
    #[serde(rename = "receiver", default)]
    pub validator: String,
    pub amount: u64,
    #[serde(default)]
    pub max_fee_per_gas: u64,
    #[serde(default)]
    pub max_priority_fee_per_gas: u64,
    #[serde(default)]
    pub nonce: u64,
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub signature: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CreateTx {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub init_code: Vec<u8>,
    #[serde(default)]
    pub init_args: Vec<u8>,
    /// Declared types of `init_args` (S1.5-FBP04): reserved for the
    /// future ABI-driven constructor selector; the MVP invokes the
    /// `constructor` export by name. Canonically encoded as the
    /// comma-joined canonical type names (empty = no params).
    #[serde(default)]
    pub constructor_params: Vec<AbiParam>,
    #[serde(default)]
    pub endowment: u64,
    /// Constructor execution budget (S1.5-FBP04): fuel for the
    /// `constructor` export; `0` = legacy deploy without init execution.
    #[serde(default)]
    pub gas_limit: u64,
    /// EIP-1559 fee cap (S5-core-P03). Replaces the Stage 4 flat `fee`.
    #[serde(default)]
    pub max_fee_per_gas: u64,
    /// EIP-1559 priority tip (S5-core-P03). Must be <= `max_fee_per_gas`.
    #[serde(default)]
    pub max_priority_fee_per_gas: u64,
    #[serde(default)]
    pub nonce: u64,
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub signature: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CallTx {
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub data: Vec<u8>,
    #[serde(default)]
    pub value: u64,
    #[serde(default)]
    pub gas_limit: u64,
    /// EIP-1559 fee cap (S5-core-P03). Replaces the Stage 4 flat `fee`.
    #[serde(default)]
    pub max_fee_per_gas: u64,
    /// EIP-1559 priority tip (S5-core-P03). Must be <= `max_fee_per_gas`.
    #[serde(default)]
    pub max_priority_fee_per_gas: u64,
    #[serde(default)]
    pub nonce: u64,
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub signature: Vec<u8>,
}

/// Open part of a threshold-encrypted mempool envelope (S5-core-P04,
/// ADR-0040, SCIP-0005). Visible to the miner before inclusion: the fee bid,
/// the declared gas budget/size, the chain id, the nonce commitment, the
/// commitment salt and the AEAD nonce. The payload itself lives in
/// [`SealedTx::ciphertext`].
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct SealedOpen {
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub max_fee_per_gas: u64,
    #[serde(default)]
    pub max_priority_fee_per_gas: u64,
    #[serde(default)]
    pub gas_limit: u64,
    #[serde(default)]
    pub payload_size: u32,
    #[serde(default)]
    pub nonce_commitment: [u8; 32],
    #[serde(default)]
    pub salt: [u8; 32],
    #[serde(default)]
    pub aead_nonce: [u8; 12],
}

/// Sealed transaction carrier (S5-core-P04, ADR-0040). `txid` is the
/// ciphertext commitment `blake3(ciphertext || salt)` and the block commits
/// to its contents without the miner seeing the inner transaction.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SealedTx {
    #[serde(default)]
    pub open: SealedOpen,
    #[serde(default)]
    pub ciphertext: Vec<u8>,
    /// Canonical signed-wrapper slot for the generic codec; always empty —
    /// the inner transaction signature is inside the sealed plaintext.
    #[serde(default)]
    pub signature: Vec<u8>,
}

/// Reveal transaction (S5-core-P04, ADR-0040): released by the trusted key
/// holder at `sealed_height + SEALED_REVEAL_DELAY` to open an included
/// `SealedTx` carrier. Carries the duplicated ciphertext so the pure core can
/// verify the commitment and AEAD tag without chain access.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RevealTx {
    #[serde(default)]
    pub chain_id: u32,
    #[serde(default)]
    pub sealed_txid: [u8; 32],
    #[serde(default)]
    pub sealed_height: u64,
    #[serde(default)]
    pub open: SealedOpen,
    #[serde(default)]
    pub ciphertext: Vec<u8>,
    #[serde(default)]
    pub key: [u8; 32],
    #[serde(default)]
    pub plaintext: Vec<u8>,
    /// Canonical signed-wrapper slot for the generic codec; always empty.
    #[serde(default)]
    pub signature: Vec<u8>,
}

/// Transaction model (S1.5-P08): three plain variants — `Transfer`
/// (EOA → EOA), `Create` (deploy WASM bytecode) and `Call` (invoke a contract
/// method) — plus the Stage 5 sealed-mempool variants `Sealed` (ciphertext
/// carrier, S5-core-P04) and `Reveal` (deferred opening at `H + N`), and the
/// gas-free `ValidatorDeposit` bookkeeping variant (S5-core-P07).
/// Every plain variant carries `chain_id` (invariant #10 replay protection),
/// `nonce` (invariant #11) and a `signature` over the canonical per-variant
/// encoding; the call/init payload is part of the signed bytes.
///
/// Serde stays compatible with the Stage 0/1 flat JSON: a `Transfer`
/// serializes to the exact legacy `{sender, receiver, amount, ...}` shape
/// (plus the `max_fee_per_gas`/`max_priority_fee_per_gas` keys, defaulting to
/// 0 on read); `Create`/`Call`/`Sealed`/`Reveal` use an internally tagged
/// `{"type":"create"|"call"|"sealed"|"reveal", ...}` form. Deserialization
/// accepts the tagged form and falls back to the legacy flat form (→ Transfer).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Transaction {
    Transfer(TransferTx),
    Create(CreateTx),
    Call(CallTx),
    Sealed(SealedTx),
    Reveal(RevealTx),
    /// S5-core-P07: validator deposit (ADR-0042 / SCIP-0007).
    ValidatorDeposit(ValidatorDepositTx),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum TaggedTransaction {
    Create(CreateTx),
    Call(CallTx),
    Sealed(SealedTx),
    Reveal(RevealTx),
    ValidatorDeposit(ValidatorDepositTx),
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum TransactionRepr {
    Tagged(TaggedTransaction),
    LegacyTransfer(TransferTx),
}

#[derive(Serialize)]
struct TaggedCreateRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    inner: &'a CreateTx,
}

#[derive(Serialize)]
struct TaggedCallRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    inner: &'a CallTx,
}

#[derive(Serialize)]
struct TaggedSealedRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    inner: &'a SealedTx,
}

#[derive(Serialize)]
struct TaggedRevealRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    inner: &'a RevealTx,
}

#[derive(Serialize)]
struct TaggedValidatorDepositRef<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(flatten)]
    inner: &'a ValidatorDepositTx,
}

impl Serialize for Transaction {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Transaction::Transfer(tx) => tx.serialize(serializer),
            Transaction::Create(tx) => TaggedCreateRef {
                kind: "create",
                inner: tx,
            }
            .serialize(serializer),
            Transaction::Call(tx) => TaggedCallRef {
                kind: "call",
                inner: tx,
            }
            .serialize(serializer),
            Transaction::Sealed(tx) => TaggedSealedRef {
                kind: "sealed",
                inner: tx,
            }
            .serialize(serializer),
            Transaction::Reveal(tx) => TaggedRevealRef {
                kind: "reveal",
                inner: tx,
            }
            .serialize(serializer),
            Transaction::ValidatorDeposit(tx) => TaggedValidatorDepositRef {
                kind: "validator_deposit",
                inner: tx,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Transaction {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match TransactionRepr::deserialize(deserializer)? {
            TransactionRepr::Tagged(TaggedTransaction::Create(tx)) => Ok(Transaction::Create(tx)),
            TransactionRepr::Tagged(TaggedTransaction::Call(tx)) => Ok(Transaction::Call(tx)),
            TransactionRepr::Tagged(TaggedTransaction::Sealed(tx)) => Ok(Transaction::Sealed(tx)),
            TransactionRepr::Tagged(TaggedTransaction::Reveal(tx)) => Ok(Transaction::Reveal(tx)),
            TransactionRepr::Tagged(TaggedTransaction::ValidatorDeposit(tx)) => {
                Ok(Transaction::ValidatorDeposit(tx))
            }
            TransactionRepr::LegacyTransfer(tx) => Ok(Transaction::Transfer(tx)),
        }
    }
}

impl Transaction {
    pub fn transfer(from: &str, to: &str, amount: u64, nonce: u64, chain_id: u32) -> Self {
        Transaction::Transfer(TransferTx {
            from: from.to_string(),
            to: to.to_string(),
            amount,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce,
            chain_id,
            signature: Vec::new(),
            is_coinbase: false,
        })
    }

    pub fn coinbase(from: &str, to: &str, amount: u64, chain_id: u32) -> Self {
        Transaction::Transfer(TransferTx {
            from: from.to_string(),
            to: to.to_string(),
            amount,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce: 0,
            chain_id,
            signature: Vec::new(),
            is_coinbase: true,
        })
    }

    /// Legacy-shape deploy (S1.5-FBP04): `gas_limit = 0` (no constructor
    /// execution budget), empty `constructor_params`. Modules without a
    /// `constructor` export deploy exactly as before.
    pub fn create(
        from: &str,
        init_code: Vec<u8>,
        init_args: Vec<u8>,
        endowment: u64,
        nonce: u64,
        chain_id: u32,
    ) -> Self {
        Transaction::Create(CreateTx {
            from: from.to_string(),
            init_code,
            init_args,
            constructor_params: Vec::new(),
            endowment,
            gas_limit: 0,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce,
            chain_id,
            signature: Vec::new(),
        })
    }

    /// Full-shape deploy (S1.5-FBP04): explicit constructor budget and
    /// declared `init_args` types.
    #[allow(clippy::too_many_arguments)]
    pub fn create_with(
        from: &str,
        init_code: Vec<u8>,
        init_args: Vec<u8>,
        constructor_params: Vec<AbiParam>,
        endowment: u64,
        gas_limit: u64,
        nonce: u64,
        chain_id: u32,
    ) -> Self {
        Transaction::Create(CreateTx {
            from: from.to_string(),
            init_code,
            init_args,
            constructor_params,
            endowment,
            gas_limit,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce,
            chain_id,
            signature: Vec::new(),
        })
    }

    pub fn call(
        from: &str,
        to: &str,
        data: Vec<u8>,
        value: u64,
        gas_limit: u64,
        nonce: u64,
        chain_id: u32,
    ) -> Self {
        Transaction::Call(CallTx {
            from: from.to_string(),
            to: to.to_string(),
            data,
            value,
            gas_limit,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce,
            chain_id,
            signature: Vec::new(),
        })
    }

    /// Construct a sealed carrier from an opened [`SealedTx`] (codec tests).
    pub fn sealed(sealed: SealedTx) -> Self {
        Transaction::Sealed(sealed)
    }

    /// Construct a reveal transaction (S5-core-P04).
    pub fn reveal(reveal: RevealTx) -> Self {
        Transaction::Reveal(reveal)
    }

    /// Construct a validator deposit (S5-core-P07, ADR-0042). Gas-free: the
    /// fee fields stay zero and the amount is moved into `stake/<validator>`.
    pub fn validator_deposit(
        from: &str,
        validator: &str,
        amount: u64,
        nonce: u64,
        chain_id: u32,
    ) -> Self {
        Transaction::ValidatorDeposit(ValidatorDepositTx {
            from: from.to_string(),
            validator: validator.to_string(),
            amount,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce,
            chain_id,
            signature: Vec::new(),
        })
    }

    pub fn is_sealed(&self) -> bool {
        matches!(self, Transaction::Sealed(_))
    }

    pub fn is_reveal(&self) -> bool {
        matches!(self, Transaction::Reveal(_))
    }

    pub fn sender(&self) -> &str {
        match self {
            Transaction::Transfer(tx) => &tx.from,
            Transaction::Create(tx) => &tx.from,
            Transaction::Call(tx) => &tx.from,
            // The sealed path has no clear sender by design (payload is
            // sealed); reveal carries the opened payload in plaintext.
            Transaction::Sealed(_) => "",
            Transaction::Reveal(_) => "",
            Transaction::ValidatorDeposit(tx) => &tx.from,
        }
    }

    /// Receiver of the transferred funds. `None` for `Create` — the contract
    /// address is derived from `(from, nonce)`, not carried in the tx.
    pub fn receiver(&self) -> Option<&str> {
        match self {
            Transaction::Transfer(tx) => Some(&tx.to),
            Transaction::Create(_) => None,
            Transaction::Call(tx) => Some(&tx.to),
            Transaction::Sealed(_) => None,
            Transaction::Reveal(_) => None,
            Transaction::ValidatorDeposit(tx) => Some(&tx.validator),
        }
    }

    pub fn nonce(&self) -> u64 {
        match self {
            Transaction::Transfer(tx) => tx.nonce,
            Transaction::Create(tx) => tx.nonce,
            Transaction::Call(tx) => tx.nonce,
            Transaction::Sealed(_) => 0,
            Transaction::Reveal(_) => 0,
            Transaction::ValidatorDeposit(tx) => tx.nonce,
        }
    }

    pub fn chain_id(&self) -> u32 {
        match self {
            Transaction::Transfer(tx) => tx.chain_id,
            Transaction::Create(tx) => tx.chain_id,
            Transaction::Call(tx) => tx.chain_id,
            Transaction::Sealed(tx) => tx.open.chain_id,
            Transaction::Reveal(tx) => tx.chain_id,
            Transaction::ValidatorDeposit(tx) => tx.chain_id,
        }
    }

    pub fn signature(&self) -> &[u8] {
        match self {
            Transaction::Transfer(tx) => &tx.signature,
            Transaction::Create(tx) => &tx.signature,
            Transaction::Call(tx) => &tx.signature,
            Transaction::Sealed(tx) => &tx.signature,
            Transaction::Reveal(tx) => &tx.signature,
            Transaction::ValidatorDeposit(tx) => &tx.signature,
        }
    }

    pub fn signature_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Transaction::Transfer(tx) => &mut tx.signature,
            Transaction::Create(tx) => &mut tx.signature,
            Transaction::Call(tx) => &mut tx.signature,
            Transaction::Sealed(tx) => &mut tx.signature,
            Transaction::Reveal(tx) => &mut tx.signature,
            Transaction::ValidatorDeposit(tx) => &mut tx.signature,
        }
    }

    /// EIP-1559 fee cap. Compatibility alias: older API/UI surfaces expose a
    /// single `fee` field; they now display the cap while the charged amount
    /// is `effective_gas_price × gas_used` (ADR-0039 §5).
    pub fn fee(&self) -> u64 {
        self.max_fee_per_gas()
    }

    pub fn max_fee_per_gas(&self) -> u64 {
        match self {
            Transaction::Transfer(tx) => tx.max_fee_per_gas,
            Transaction::Create(tx) => tx.max_fee_per_gas,
            Transaction::Call(tx) => tx.max_fee_per_gas,
            Transaction::Sealed(tx) => tx.open.max_fee_per_gas,
            Transaction::Reveal(tx) => tx.open.max_fee_per_gas,
            Transaction::ValidatorDeposit(tx) => tx.max_fee_per_gas,
        }
    }

    pub fn max_priority_fee_per_gas(&self) -> u64 {
        match self {
            Transaction::Transfer(tx) => tx.max_priority_fee_per_gas,
            Transaction::Create(tx) => tx.max_priority_fee_per_gas,
            Transaction::Call(tx) => tx.max_priority_fee_per_gas,
            Transaction::Sealed(tx) => tx.open.max_priority_fee_per_gas,
            Transaction::Reveal(tx) => tx.open.max_priority_fee_per_gas,
            Transaction::ValidatorDeposit(tx) => tx.max_priority_fee_per_gas,
        }
    }

    /// Transferred amount: `Transfer.amount`, `Create.endowment`,
    /// `Call.value`.
    pub fn value(&self) -> u64 {
        match self {
            Transaction::Transfer(tx) => tx.amount,
            Transaction::Create(tx) => tx.endowment,
            Transaction::Call(tx) => tx.value,
            Transaction::Sealed(_) => 0,
            Transaction::Reveal(_) => 0,
            Transaction::ValidatorDeposit(tx) => tx.amount,
        }
    }

    pub fn is_coinbase(&self) -> bool {
        match self {
            Transaction::Transfer(tx) => tx.is_coinbase,
            Transaction::Create(_) => false,
            Transaction::Call(_) => false,
            Transaction::Sealed(_) => false,
            Transaction::Reveal(_) => false,
            Transaction::ValidatorDeposit(_) => false,
        }
    }
}

/// Chain snapshot for sync channel and GUI updates
#[derive(Clone, Debug)]
pub struct ChainSnapshot {
    pub chain: Vec<Block>,
    pub balances: HashMap<String, AccountState>,
    pub difficulty: u32,
    pub mempool_txs: Vec<Transaction>,
    pub total_work: U256,
}

/// Agent identifier for AI agent operations (33-byte secp256k1 public key)
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentId(pub [u8; 33]);

impl Serialize for AgentId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for AgentId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct AgentIdVisitor;

        impl<'de> serde::de::Visitor<'de> for AgentIdVisitor {
            type Value = AgentId;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("33-byte agent ID")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                if bytes.len() != 33 {
                    return Err(E::custom(format!("Expected 33 bytes, got {}", bytes.len())));
                }
                let mut array = [0u8; 33];
                array.copy_from_slice(bytes);
                Ok(AgentId(array))
            }

            // serde_json (and other self-describing formats) serialize
            // `serialize_bytes` as a JSON array of numbers and replay it back
            // via `visit_seq`, not `visit_bytes` — without this arm the
            // serialize/deserialize round-trip fails with
            // "invalid type: sequence, expected 33-byte agent ID".
            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut array = [0u8; 33];
                for (i, slot) in array.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| serde::de::Error::invalid_length(i, &"33 bytes"))?;
                }
                if seq.next_element::<u8>()?.is_some() {
                    return Err(serde::de::Error::invalid_length(34, &"exactly 33 bytes"));
                }
                Ok(AgentId(array))
            }
        }

        deserializer.deserialize_bytes(AgentIdVisitor)
    }
}

/// Address type for blockchain operations (bech32-encoded string)
pub type Address = String;
