//! Stateless validation witnesses (S1-P07 baseline, S3-P11 wire layer).
//!
//! [`StateWitness`] carries, for every address a block touches, the
//! account's pre-image and a Sparse-Merkle sibling proof anchored at
//! `pre_state_root`; [`verify_block_stateless`] checks coverage, every
//! proof, and the recomputed post-state root against the header — so a
//! light client validates a block **without** holding the full state.
//!
//! **S3-P11 deviations (FBP, fixed here and in the commit):**
//!
//! - **SMT, not Verkle.** The proofs are over the current sorted-range SMT
//!   (`sparse_merkle.rs`), not a Verkle trie. Replacing SMT with Verkle is
//!   consensus-breaking and SCIP-gated (ADR-0006 + Stage 2 residual §3);
//!   Stage 3 ships the wire + node path over the existing SMT so the
//!   light-client DoD is met functionally, Verkle stays a separate SCIP.
//! - **Wire integration deferred.** The canonical codec below is *not*
//!   wired into the `strangecoin-net` message enum — carrying witnesses
//!   over gossip/sync is Stage 4+ residual. Stage 3 exposes the codec,
//!   the node-side API and tests only.
//! - **Pre-state reconstruction (BF-S3-P04).** `build_witness` needs the
//!   *full* pre-state (the SMT proof spans every leaf). The node-side
//!   `BlockchainFacade::build_witness_for_block` no longer replays
//!   `chain[..height]` unconditionally: it rolls the current state back
//!   with `state_history` pre-apply deltas (one height for the tip, a bounded
//!   window inside retention), checks the reconstructed root against the
//!   parent header and falls back to full replay outside the window or on a
//!   history gap. The wire codec is unchanged.
//!
//! **BF-S3-P03 — contract blocks:** the v1 path is fail-closed (variant B):
//! any block carrying [`Transaction::Create`] or [`Transaction::Call`] is
//! rejected up front with [`CoreError::ContractBlockUnsupported`]. S4-res-P03
//! adds variant A: `WITNESS_FORMAT_VERSION = 2` carries full storage-sibling
//! proofs and code preimages, and [`verify_block_stateless_with_vm`] executes
//! the contract VM on a reconstructed partial state (core stays 0 I/O — the
//! runtime is injected through [`VmExecutor`]). v1 bodies stay byte-stable and
//! decodable read-only; contract blocks verified from a v1 body still fail
//! closed (ADR-0024 Amendment E).
//!
//! **Codec determinism** (Stage 3 determinism checklist, V-21 extension):
//! `serialize_state_witness` is a pure byte function — no time, no RNG,
//! no I/O — and sorts proofs by address bytes, so one `StateWitness`
//! always encodes to the same bytes regardless of `HashMap` iteration
//! order; decode rejects unsorted input, keeping the representation
//! canonical in both directions.

use std::collections::HashMap;

use crate::address::derive_contract_address;
use crate::error::CoreError;
use crate::serialize::{read_string, read_u32_be, read_u64_be};
use crate::types::{Account, Block, ContractAccount, Transaction};
use crate::vm::{VmExecutor, BLOCK_GAS_LIMIT, MAX_CODE_SIZE};

use super::contract_storage::ContractStorageMap;
use super::inner::State;
use super::sparse_merkle::{
    contract_storage_root, prove_storage, receipts_subroot, verify_storage_proof, LeafUpdate,
    SparseMerkleTrie,
};

/// Wire format version of [`serialize_state_witness`]. Kept separate from
/// `serialize::FORMAT_VERSION` (block/tx/header wire): witness bytes travel
/// alongside a block, never inside its commitment, so the two versions
/// evolve independently. Bump on any incompatible layout change.
pub const WITNESS_FORMAT_VERSION: u8 = 1;

/// Minimum wire size of one encoded [`AccountProof`]: address length
/// prefix (4) + balance (8) + nonce (8) + code_hash tag (1) +
/// storage_root tag (1) + key_hash (32) + proof hash count (4).
const MIN_ACCOUNT_PROOF_WIRE_LEN: usize = 4 + 8 + 8 + 1 + 1 + 32 + 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountProof {
    pub balance: u64,
    pub nonce: u64,
    /// `Some` iff the proven account is a contract (S1.5-P07).
    pub code_hash: Option<[u8; 32]>,
    /// `Some` iff the proven account is a contract (S1.5-P07).
    pub storage_root: Option<[u8; 32]>,
    pub key_hash: [u8; 32],
    pub proof: Vec<[u8; 32]>,
}

impl AccountProof {
    pub fn account(&self) -> Account {
        match (self.code_hash, self.storage_root) {
            (Some(code_hash), Some(storage_root)) => Account::Contract(ContractAccount {
                code_hash,
                storage_root,
                nonce: self.nonce,
                balance: self.balance,
            }),
            _ => Account::eoa(self.balance, self.nonce),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateWitness {
    pub pre_state_root: [u8; 32],
    pub proofs: HashMap<String, AccountProof>,
}

/// Canonical binary encoding of `witness` (S3-P11, invariant-style like
/// `serialize_block`): `WITNESS_FORMAT_VERSION` byte, `pre_state_root`,
/// then the proofs **sorted by address bytes** — a `HashMap` iterates in
/// an arbitrary order, so sorting is what makes the encoding deterministic
/// (Stage 3 determinism checklist). Pure function: no time, no RNG, no I/O.
///
/// The encoded witness is *not* part of any block commitment; it is relayed
/// beside the block (wire integration — Stage 4+ residual, module docs).
pub fn serialize_state_witness(witness: &StateWitness) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(WITNESS_FORMAT_VERSION);
    out.extend_from_slice(&witness.pre_state_root);

    let mut proofs: Vec<(&String, &AccountProof)> = witness.proofs.iter().collect();
    proofs.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));

    out.extend_from_slice(&(proofs.len() as u32).to_be_bytes());
    for (address, proof) in proofs {
        out.extend_from_slice(&(address.len() as u32).to_be_bytes());
        out.extend_from_slice(address.as_bytes());
        serialize_account_proof(&mut out, proof);
    }
    out
}

/// Inverse of [`serialize_state_witness`]. Rejects unknown versions,
/// truncated buffers, proof counts that cannot fit the remainder (no
/// oversized allocation before the sanity check), addresses that are not
/// in strictly-ascending order (a duplicate or shuffled encoding is not
/// canonical) and trailing bytes — mirroring `deserialize_block`.
pub fn deserialize_state_witness(bytes: &[u8]) -> Result<StateWitness, &'static str> {
    if bytes.len() < 1 + 32 + 4 {
        return Err("Witness too short");
    }
    if bytes[0] != WITNESS_FORMAT_VERSION {
        return Err("Unknown witness format version");
    }
    let mut offset = 1;
    let mut pre_state_root = [0u8; 32];
    pre_state_root.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;

    let count = read_u32_be(bytes, &mut offset)? as usize;
    let remaining = bytes.len() - offset;
    if count > remaining / MIN_ACCOUNT_PROOF_WIRE_LEN {
        return Err("Proof count exceeds buffer");
    }

    let mut proofs = HashMap::with_capacity(count);
    let mut prev_address: Option<Vec<u8>> = None;
    for _ in 0..count {
        let address = read_string(bytes, &mut offset)?;
        if let Some(prev) = &prev_address {
            if address.as_bytes() <= prev.as_slice() {
                return Err("Proof addresses not in strictly ascending order");
            }
        }
        prev_address = Some(address.as_bytes().to_vec());
        let proof = deserialize_account_proof(bytes, &mut offset)?;
        proofs.insert(address, proof);
    }
    if offset != bytes.len() {
        return Err("Trailing bytes after witness");
    }

    Ok(StateWitness {
        pre_state_root,
        proofs,
    })
}

fn serialize_account_proof(out: &mut Vec<u8>, proof: &AccountProof) {
    out.extend_from_slice(&proof.balance.to_be_bytes());
    out.extend_from_slice(&proof.nonce.to_be_bytes());
    match proof.code_hash {
        Some(hash) => {
            out.push(1);
            out.extend_from_slice(&hash);
        }
        None => out.push(0),
    }
    match proof.storage_root {
        Some(root) => {
            out.push(1);
            out.extend_from_slice(&root);
        }
        None => out.push(0),
    }
    out.extend_from_slice(&proof.key_hash);
    out.extend_from_slice(&(proof.proof.len() as u32).to_be_bytes());
    for hash in &proof.proof {
        out.extend_from_slice(hash);
    }
}

fn deserialize_account_proof(
    bytes: &[u8],
    offset: &mut usize,
) -> Result<AccountProof, &'static str> {
    let balance = read_u64_be(bytes, offset)?;
    let nonce = read_u64_be(bytes, offset)?;
    let code_hash = read_optional_hash32(bytes, offset, "Invalid code_hash tag")?;
    let storage_root = read_optional_hash32(bytes, offset, "Invalid storage_root tag")?;
    let key_hash = read_hash32(bytes, offset)?;
    let hash_count = read_u32_be(bytes, offset)? as usize;
    let remaining = bytes.len() - *offset;
    if hash_count > remaining / 32 {
        return Err("Proof hash count exceeds buffer");
    }
    let mut proof = Vec::with_capacity(hash_count);
    for _ in 0..hash_count {
        proof.push(read_hash32(bytes, offset)?);
    }
    Ok(AccountProof {
        balance,
        nonce,
        code_hash,
        storage_root,
        key_hash,
        proof,
    })
}

fn read_hash32(bytes: &[u8], offset: &mut usize) -> Result<[u8; 32], &'static str> {
    if *offset + 32 > bytes.len() {
        return Err("Buffer too short for 32-byte hash");
    }
    let mut hash = [0u8; 32];
    hash.copy_from_slice(&bytes[*offset..*offset + 32]);
    *offset += 32;
    Ok(hash)
}

fn read_optional_hash32(
    bytes: &[u8],
    offset: &mut usize,
    what: &'static str,
) -> Result<Option<[u8; 32]>, &'static str> {
    if *offset >= bytes.len() {
        return Err("Buffer too short for optional hash tag");
    }
    match bytes[*offset] {
        0 => {
            *offset += 1;
            Ok(None)
        }
        1 => {
            *offset += 1;
            Ok(Some(read_hash32(bytes, offset)?))
        }
        _ => Err(what),
    }
}

/// S5-core-P04: sealed/reveal blocks are outside the stateless witness
/// surface (the inner transaction is only known at reveal time and its
/// carrier semantics are state-deferred). Fail closed rather than build a
/// witness that silently omits them.
fn reject_encrypted_path_for_witness(block: &Block) -> Result<(), CoreError> {
    if block.transactions.iter().any(|tx| {
        tx.is_sealed() || tx.is_reveal() || matches!(tx, Transaction::ValidatorDeposit(_))
    }) {
        return Err(CoreError::UnsupportedTxType {
            reason: "sealed/reveal/validator-deposit transactions are not covered by stateless witnesses".to_string(),
        });
    }
    Ok(())
}

pub fn build_witness(pre_state: &State, block: &Block) -> Result<StateWitness, CoreError> {
    reject_encrypted_path_for_witness(block)?;
    let pre_state_root = SparseMerkleTrie::compute_root(&pre_state.balances);
    let trie = build_trie(pre_state);

    let mut proofs = HashMap::new();
    let touched = touched_addresses(block);

    for addr in &touched {
        let account = pre_state.balances.get(addr).cloned().unwrap_or_default();
        let key_hash = *blake3::hash(addr.as_bytes()).as_bytes();
        let proof = trie.prove(addr, &account)?;
        let (code_hash, storage_root) = match &account {
            Account::Contract(contract) => (Some(contract.code_hash), Some(contract.storage_root)),
            Account::Eoa(_) => (None, None),
        };
        proofs.insert(
            addr.clone(),
            AccountProof {
                balance: account.balance(),
                nonce: account.nonce(),
                code_hash,
                storage_root,
                key_hash,
                proof,
            },
        );
    }

    Ok(StateWitness {
        pre_state_root,
        proofs,
    })
}

/// Stateless verification of `block` against `parent_state_root` with a
/// Merkle witness (BUG-S1-003). `chain_id` pins the validating network
/// (BUG-S1-004) — the caller supplies the expected network constant; the
/// state transition rejects foreign-chain transactions and applies the
/// chain's own coinbase reward schedule.
///
/// Contract blocks are rejected explicitly (BF-S3-P03, variant B): a
/// `Create`/`Call` transaction returns [`CoreError::ContractBlockUnsupported`]
/// *before* any witness data is inspected, so a light client never mistakes
/// an unverifiable contract block for a verified transfer block.
pub fn verify_block_stateless(
    parent_state_root: &[u8; 32],
    block: &Block,
    chain_id: u32,
    witness: &StateWitness,
) -> Result<(), CoreError> {
    // S5-core-P07: staking bookkeeping touches a reserved synthetic account;
    // a light client must use full-node replay rather than a transfer witness.
    if block
        .transactions
        .iter()
        .any(|tx| matches!(tx, Transaction::ValidatorDeposit(_)))
    {
        return Err(CoreError::UnsupportedTxType {
            reason: "validator deposits are not covered by stateless witnesses".to_string(),
        });
    }
    if block.transactions.iter().any(|tx| {
        matches!(
            tx,
            Transaction::Create(_)
                | Transaction::Call(_)
                | Transaction::Sealed(_)
                | Transaction::Reveal(_)
        )
    }) {
        return Err(CoreError::ContractBlockUnsupported);
    }

    if witness.pre_state_root != *parent_state_root {
        return Err(CoreError::WitnessVerificationFailed);
    }

    for (addr, account_proof) in &witness.proofs {
        let account = account_proof.account();
        if !SparseMerkleTrie::verify_proof(parent_state_root, addr, &account, &account_proof.proof)
        {
            return Err(CoreError::WitnessVerificationFailed);
        }
    }

    // apply_block on a partial state defaults a missing account to (0, 0):
    // the witness must cover every address the block touches, or a stripped
    // proof would silently invent an absent pre-image.
    for addr in touched_addresses(block) {
        if !witness.proofs.contains_key(&addr) {
            return Err(CoreError::WitnessVerificationFailed);
        }
    }

    let mut reconstructed = State::new();
    for (addr, account_proof) in &witness.proofs {
        reconstructed
            .balances
            .insert(addr.clone(), account_proof.account());
    }

    let post_state = super::inner::apply_block(&reconstructed, block, chain_id)?;

    // Recompute the post-state root from the parent root, the witness proofs
    // and the applied block (BUG-S1-003, S1-P07 КГ, invariant #19), then
    // compare it with the commitment in the header.
    let updates: Vec<LeafUpdate<'_>> = witness
        .proofs
        .iter()
        .map(|(addr, account_proof)| LeafUpdate {
            address: addr,
            pre: account_proof.account(),
            proof: &account_proof.proof,
            post: post_state.balances.get(addr).cloned().unwrap_or_default(),
        })
        .collect();
    let computed = SparseMerkleTrie::root_after_updates(parent_state_root, &updates)?;

    // Genesis (index 0) is exempt from the commitment (invariant #19, same
    // rule as `root_after` / SCIP-0002); a non-genesis zero root can never
    // match the recomputed value and is rejected.
    if block.index == 0 && block.state_root == [0u8; 32] {
        return Ok(());
    }
    if block.state_root != computed {
        return Err(CoreError::PostStateRootMismatch {
            expected: block.state_root,
            got: computed,
        });
    }

    Ok(())
}

fn build_trie(state: &State) -> SparseMerkleTrie {
    let mut trie = SparseMerkleTrie::new();
    let mut sorted: Vec<(&String, &Account)> = state.balances.iter().collect();
    sorted.sort_by_key(|(addr, _)| *blake3::hash(addr.as_bytes()).as_bytes());
    for (addr, account) in sorted {
        trie.insert(addr, account);
    }
    trie
}

/// Addresses whose pre-image a witness for `block` must prove: coinbase
/// receivers plus senders/receivers of every other transaction, deduplicated
/// in first-seen order. Public for the node-side `state_history` rollback
/// (BF-S3-P04) so both paths derive the same touched set from one source.
pub fn touched_addresses(block: &Block) -> Vec<String> {
    let mut addresses = Vec::new();
    for tx in &block.transactions {
        if tx.is_coinbase() {
            if let Some(receiver) = tx.receiver() {
                if !addresses.contains(&receiver.to_string()) {
                    addresses.push(receiver.to_string());
                }
            }
        } else {
            if !addresses.contains(&tx.sender().to_string()) {
                addresses.push(tx.sender().to_string());
            }
            if let Some(receiver) = tx.receiver() {
                if !addresses.contains(&receiver.to_string()) {
                    addresses.push(receiver.to_string());
                }
            }
        }
    }
    addresses
}

// ---------------------------------------------------------------------------
// Witness v2 — stateless contract execution (S4-res-P03, ADR-0024 Amendment E)
// ---------------------------------------------------------------------------

/// Current witness format. Version 1 stays byte-stable and readable; v2 adds
/// storage-sibling proofs and code preimages for contract accounts.
pub const WITNESS_FORMAT_VERSION_V2: u8 = 2;

const SMT_DEPTH: usize = 256;
const MIN_ACCOUNT_PROOF_V2_WIRE_LEN: usize = 4 + 8 + 8 + 1 + 1 + 32 + 4 + SMT_DEPTH * 32 + 4 + 4;
const MIN_SLOT_PROOF_WIRE_LEN: usize = 32 + 4 + 4 + SMT_DEPTH * 32;

/// Full pre-image + SMT sibling path of one contract storage slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageProof {
    pub slot_key: [u8; 32],
    pub value: Vec<u8>,
    pub proof: Vec<[u8; 32]>,
}

/// v2 account proof: the v1 fields plus the code preimage and the **full** set
/// of storage slots (each with its own 256-sibling path). The empty slot set
/// commits to the `[0u8; 32]` storage-root sentinel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountProofV2 {
    pub balance: u64,
    pub nonce: u64,
    pub code_hash: Option<[u8; 32]>,
    pub storage_root: Option<[u8; 32]>,
    pub key_hash: [u8; 32],
    pub proof: Vec<[u8; 32]>,
    pub code: Option<Vec<u8>>,
    pub storage: Vec<StorageProof>,
}

impl AccountProofV2 {
    pub fn account(&self) -> Account {
        match (self.code_hash, self.storage_root) {
            (Some(code_hash), Some(storage_root)) => Account::Contract(ContractAccount {
                code_hash,
                storage_root,
                nonce: self.nonce,
                balance: self.balance,
            }),
            _ => Account::eoa(self.balance, self.nonce),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateWitnessV2 {
    pub pre_state_root: [u8; 32],
    pub proofs: HashMap<String, AccountProofV2>,
}

impl From<StateWitness> for StateWitnessV2 {
    fn from(v1: StateWitness) -> Self {
        Self {
            pre_state_root: v1.pre_state_root,
            proofs: v1
                .proofs
                .into_iter()
                .map(|(address, proof)| {
                    (
                        address,
                        AccountProofV2 {
                            balance: proof.balance,
                            nonce: proof.nonce,
                            code_hash: proof.code_hash,
                            storage_root: proof.storage_root,
                            key_hash: proof.key_hash,
                            proof: proof.proof,
                            code: None,
                            storage: Vec::new(),
                        },
                    )
                })
                .collect(),
        }
    }
}

/// Read the format byte without decoding the body. `None` for an empty buffer.
pub fn witness_format_version(bytes: &[u8]) -> Option<u8> {
    bytes.first().copied()
}

/// Canonical v2 encoding: version byte, pre-state root, then proofs sorted by
/// address bytes and slots sorted by key bytes. Pure function — no I/O, no
/// clock, no RNG (Stage 3/4 determinism checklist).
pub fn serialize_state_witness_v2(witness: &StateWitnessV2) -> Vec<u8> {
    let mut out = vec![WITNESS_FORMAT_VERSION_V2];
    out.extend_from_slice(&witness.pre_state_root);

    let mut proofs: Vec<(&String, &AccountProofV2)> = witness.proofs.iter().collect();
    proofs.sort_by(|(a, _), (b, _)| a.as_bytes().cmp(b.as_bytes()));
    out.extend_from_slice(&(proofs.len() as u32).to_be_bytes());
    for (address, proof) in proofs {
        out.extend_from_slice(&(address.len() as u32).to_be_bytes());
        out.extend_from_slice(address.as_bytes());
        serialize_account_proof_v2(&mut out, proof);
    }
    out
}

fn serialize_account_proof_v2(out: &mut Vec<u8>, proof: &AccountProofV2) {
    out.extend_from_slice(&proof.balance.to_be_bytes());
    out.extend_from_slice(&proof.nonce.to_be_bytes());
    match proof.code_hash {
        Some(hash) => {
            out.push(1);
            out.extend_from_slice(&hash);
        }
        None => out.push(0),
    }
    match proof.storage_root {
        Some(root) => {
            out.push(1);
            out.extend_from_slice(&root);
        }
        None => out.push(0),
    }
    out.extend_from_slice(&proof.key_hash);
    out.extend_from_slice(&(proof.proof.len() as u32).to_be_bytes());
    for hash in &proof.proof {
        out.extend_from_slice(hash);
    }
    match &proof.code {
        Some(code) => {
            out.extend_from_slice(&(code.len() as u32).to_be_bytes());
            out.extend_from_slice(code);
        }
        None => out.extend_from_slice(&0u32.to_be_bytes()),
    }

    let mut slots: Vec<&StorageProof> = proof.storage.iter().collect();
    slots.sort_by_key(|slot| slot.slot_key);
    out.extend_from_slice(&(slots.len() as u32).to_be_bytes());
    for slot in slots {
        out.extend_from_slice(&slot.slot_key);
        out.extend_from_slice(&(slot.value.len() as u32).to_be_bytes());
        out.extend_from_slice(&slot.value);
        out.extend_from_slice(&(slot.proof.len() as u32).to_be_bytes());
        for hash in &slot.proof {
            out.extend_from_slice(hash);
        }
    }
}

/// Decoder for both versions. Version 1 is accepted read-only (no code or
/// storage evidence, so a contract block fails closed during verification);
/// version 2 is the canonical stateless-VM format. Any other byte is rejected
/// before allocation — v1 bytes are never silently reinterpreted as v2
/// (ADR-0024 Amendments D/E).
pub fn deserialize_state_witness_v2(bytes: &[u8]) -> Result<StateWitnessV2, &'static str> {
    match witness_format_version(bytes) {
        Some(1) => deserialize_state_witness(bytes).map(Into::into),
        Some(2) => deserialize_state_witness_v2_body(bytes),
        _ => Err("Unknown witness format version"),
    }
}

fn deserialize_state_witness_v2_body(bytes: &[u8]) -> Result<StateWitnessV2, &'static str> {
    if bytes.len() < 1 + 32 + 4 {
        return Err("Witness too short");
    }
    if bytes[0] != WITNESS_FORMAT_VERSION_V2 {
        return Err("Unknown witness format version");
    }
    let mut offset = 1;
    let mut pre_state_root = [0u8; 32];
    pre_state_root.copy_from_slice(&bytes[offset..offset + 32]);
    offset += 32;

    let count = read_u32_be(bytes, &mut offset)? as usize;
    if count > (bytes.len() - offset) / MIN_ACCOUNT_PROOF_V2_WIRE_LEN {
        return Err("Proof count exceeds buffer");
    }
    let mut proofs = HashMap::with_capacity(count);
    let mut prev_address: Option<Vec<u8>> = None;
    for _ in 0..count {
        let address = read_string(bytes, &mut offset)?;
        if let Some(prev) = &prev_address {
            if address.as_bytes() <= prev.as_slice() {
                return Err("Proof addresses not in strictly ascending order");
            }
        }
        prev_address = Some(address.as_bytes().to_vec());
        let proof = deserialize_account_proof_v2(bytes, &mut offset)?;
        proofs.insert(address, proof);
    }
    if offset != bytes.len() {
        return Err("Trailing bytes after witness");
    }
    Ok(StateWitnessV2 {
        pre_state_root,
        proofs,
    })
}

fn read_bytes(bytes: &[u8], offset: &mut usize, len: usize) -> Result<Vec<u8>, &'static str> {
    if len > bytes.len().saturating_sub(*offset) {
        return Err("Buffer too short for byte field");
    }
    let out = bytes[*offset..*offset + len].to_vec();
    *offset += len;
    Ok(out)
}

fn deserialize_account_proof_v2(
    bytes: &[u8],
    offset: &mut usize,
) -> Result<AccountProofV2, &'static str> {
    let balance = read_u64_be(bytes, offset)?;
    let nonce = read_u64_be(bytes, offset)?;
    let code_hash = read_optional_hash32(bytes, offset, "Invalid code_hash tag")?;
    let storage_root = read_optional_hash32(bytes, offset, "Invalid storage_root tag")?;
    if code_hash.is_some() != storage_root.is_some() {
        return Err("Mixed contract tags in proof");
    }
    let is_contract = code_hash.is_some();
    let key_hash = read_hash32(bytes, offset)?;
    let hash_count = read_u32_be(bytes, offset)? as usize;
    if hash_count != SMT_DEPTH {
        return Err("Invalid account proof length");
    }
    let mut proof = Vec::with_capacity(SMT_DEPTH);
    for _ in 0..SMT_DEPTH {
        proof.push(read_hash32(bytes, offset)?);
    }

    let code_len = read_u32_be(bytes, offset)? as usize;
    if code_len > MAX_CODE_SIZE {
        return Err("Contract code exceeds size limit");
    }
    let code_bytes = read_bytes(bytes, offset, code_len)?;
    let code = if code_len == 0 {
        None
    } else {
        if !is_contract {
            return Err("Contract code on EOA proof");
        }
        Some(code_bytes)
    };

    let slot_count = read_u32_be(bytes, offset)? as usize;
    if slot_count > (bytes.len() - *offset) / MIN_SLOT_PROOF_WIRE_LEN {
        return Err("Storage proof count exceeds buffer");
    }
    if slot_count > 0 && !is_contract {
        return Err("Storage proof on EOA proof");
    }
    let mut storage = Vec::with_capacity(slot_count);
    let mut prev_key: Option<[u8; 32]> = None;
    for _ in 0..slot_count {
        let slot_key = read_hash32(bytes, offset)?;
        if let Some(prev) = prev_key {
            if slot_key <= prev {
                return Err("Storage proofs not in strictly ascending order");
            }
        }
        prev_key = Some(slot_key);
        let value_len = read_u32_be(bytes, offset)? as usize;
        let value = read_bytes(bytes, offset, value_len)?;
        let siblings = read_u32_be(bytes, offset)? as usize;
        if siblings != SMT_DEPTH {
            return Err("Invalid storage proof length");
        }
        let mut sibling_hashes = Vec::with_capacity(SMT_DEPTH);
        for _ in 0..SMT_DEPTH {
            sibling_hashes.push(read_hash32(bytes, offset)?);
        }
        storage.push(StorageProof {
            slot_key,
            value,
            proof: sibling_hashes,
        });
    }

    Ok(AccountProofV2 {
        balance,
        nonce,
        code_hash,
        storage_root,
        key_hash,
        proof,
        code,
        storage,
    })
}

/// Contract addresses deployed by `Create` transactions in block order. The
/// sender nonce is the *pre-state* nonce for the first create and increments
/// for each subsequent create (matching `apply_create`). `nonce_of` is
/// injected so the same helper serves build (from `State`) and verify (from
/// the proven pre-images).
fn created_addresses(
    block: &Block,
    nonce_of: impl Fn(&str) -> u64,
    chain_id: u32,
) -> Result<Vec<String>, CoreError> {
    let mut nonces: HashMap<String, u64> = HashMap::new();
    let mut created = Vec::new();
    for tx in &block.transactions {
        if let Transaction::Create(_) = tx {
            let sender = tx.sender().to_string();
            let nonce = *nonces
                .entry(sender.clone())
                .or_insert_with(|| nonce_of(&sender));
            let address = derive_contract_address(&sender, nonce, chain_id)?;
            if !created.contains(&address) {
                created.push(address);
            }
            nonces.insert(sender, nonce + 1);
        }
    }
    Ok(created)
}

/// Build the version-2 witness for a contract-capable light client. `codes`
/// supplies the WASM preimages of contracts already deployed in `pre_state`
/// (the node keeps them in its code registry — core never does I/O). Every
/// slot of every touched contract is proven, so the verifier can recompute the
/// post `storage_root` without a full-state read.
pub fn build_witness_v2(
    pre_state: &State,
    block: &Block,
    chain_id: u32,
    codes: &HashMap<String, Vec<u8>>,
) -> Result<StateWitnessV2, CoreError> {
    reject_encrypted_path_for_witness(block)?;
    let pre_state_root = SparseMerkleTrie::compute_root(&pre_state.balances);
    let trie = build_trie(pre_state);

    let mut touched = touched_addresses(block);
    for address in created_addresses(block, |addr| pre_state.get_nonce(addr), chain_id)? {
        if !touched.contains(&address) {
            touched.push(address);
        }
    }

    let storage_guard = pre_state
        .contract_storage
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut proofs = HashMap::with_capacity(touched.len());
    for addr in &touched {
        let account = pre_state.balances.get(addr).cloned().unwrap_or_default();
        let key_hash = *blake3::hash(addr.as_bytes()).as_bytes();
        let proof = trie.prove(addr, &account)?;
        let (code_hash, storage_root) = match &account {
            Account::Contract(contract) => (Some(contract.code_hash), Some(contract.storage_root)),
            Account::Eoa(_) => (None, None),
        };
        let (mut code, mut slots) = (None, Vec::new());
        if let Account::Contract(_) = &account {
            code = codes.get(addr).cloned();
            if let Some(entries) = storage_guard.get(addr) {
                let mut keys: Vec<[u8; 32]> = entries.keys().copied().collect();
                keys.sort();
                for key in keys {
                    let value = entries.get(&key).cloned().unwrap_or_default();
                    let siblings = prove_storage(entries, &key)?;
                    slots.push(StorageProof {
                        slot_key: key,
                        value,
                        proof: siblings,
                    });
                }
            }
        }
        proofs.insert(
            addr.clone(),
            AccountProofV2 {
                balance: account.balance(),
                nonce: account.nonce(),
                code_hash,
                storage_root,
                key_hash,
                proof,
                code,
                storage: slots,
            },
        );
    }

    Ok(StateWitnessV2 {
        pre_state_root,
        proofs,
    })
}

/// S4-res-P03 variant A: verify a block (including `Create`/`Call`) against
/// an already-verified parent root by executing the contract VM on a state
/// reconstructed solely from the v2 witness. The runtime is injected as a
/// [`VmExecutor`], so `strangecoin-core` stays free of I/O. Every account and
/// storage input is anchored to the parent root; execution is bounded by the
/// same `BLOCK_GAS_LIMIT` a full node enforces, and every failure is typed.
pub fn verify_block_stateless_with_vm<V: VmExecutor>(
    parent_state_root: &[u8; 32],
    block: &Block,
    chain_id: u32,
    witness: &StateWitnessV2,
    vm: &mut V,
) -> Result<(), CoreError> {
    reject_encrypted_path_for_witness(block)?;
    if witness.pre_state_root != *parent_state_root {
        return Err(CoreError::WitnessVerificationFailed);
    }

    let mut total_gas = 0u64;
    for tx in &block.transactions {
        let limit = match tx {
            Transaction::Create(create) => create.gas_limit,
            Transaction::Call(call) => call.gas_limit,
            _ => 0,
        };
        total_gas = total_gas
            .checked_add(limit)
            .ok_or(CoreError::WitnessGasLimitExceeded {
                total: u64::MAX,
                limit: BLOCK_GAS_LIMIT,
            })?;
    }
    if total_gas > BLOCK_GAS_LIMIT {
        return Err(CoreError::WitnessGasLimitExceeded {
            total: total_gas,
            limit: BLOCK_GAS_LIMIT,
        });
    }

    let mut reconstructed = State::new();
    let mut contract_storage: ContractStorageMap = HashMap::new();
    let mut pre_nonces: HashMap<String, u64> = HashMap::with_capacity(witness.proofs.len());

    for (addr, account_proof) in &witness.proofs {
        let account = account_proof.account();
        if account_proof.key_hash != *blake3::hash(addr.as_bytes()).as_bytes() {
            return Err(CoreError::WitnessVerificationFailed);
        }
        if !SparseMerkleTrie::verify_proof(parent_state_root, addr, &account, &account_proof.proof)
        {
            return Err(CoreError::WitnessVerificationFailed);
        }
        pre_nonces.insert(addr.clone(), account_proof.nonce);
        reconstructed.balances.insert(addr.clone(), account);

        match (account_proof.code_hash, account_proof.storage_root) {
            (Some(code_hash), Some(storage_root)) => {
                let mut entries = HashMap::new();
                if storage_root == [0u8; 32] {
                    if !account_proof.storage.is_empty() {
                        return Err(CoreError::WitnessStorageProofFailed {
                            contract: addr.clone(),
                            slot: [0u8; 32],
                        });
                    }
                } else {
                    for slot in &account_proof.storage {
                        if !verify_storage_proof(
                            &storage_root,
                            &slot.slot_key,
                            &slot.value,
                            &slot.proof,
                        ) {
                            return Err(CoreError::WitnessStorageProofFailed {
                                contract: addr.clone(),
                                slot: slot.slot_key,
                            });
                        }
                        entries.insert(slot.slot_key, slot.value.clone());
                    }
                    if contract_storage_root(&entries) != storage_root {
                        return Err(CoreError::WitnessStorageProofFailed {
                            contract: addr.clone(),
                            slot: [0u8; 32],
                        });
                    }
                }
                if let Some(code) = &account_proof.code {
                    if *blake3::hash(code).as_bytes() != code_hash {
                        return Err(CoreError::WitnessCodeHashMismatch {
                            address: addr.clone(),
                        });
                    }
                    vm.register_code(addr, code.clone())?;
                }
                contract_storage.insert(addr.clone(), entries);
            }
            (None, None) => {
                if account_proof.code.is_some() || !account_proof.storage.is_empty() {
                    return Err(CoreError::WitnessVerificationFailed);
                }
            }
            _ => return Err(CoreError::WitnessVerificationFailed),
        }
    }
    *reconstructed
        .contract_storage
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = contract_storage;

    // A stripped pre-image must not silently default to an empty account —
    // including the address of a contract deployed by this very block.
    let mut touched = touched_addresses(block);
    for address in created_addresses(block, |addr| *pre_nonces.get(addr).unwrap_or(&0), chain_id)? {
        if !touched.contains(&address) {
            touched.push(address);
        }
    }
    for addr in touched {
        if !witness.proofs.contains_key(&addr) {
            return Err(CoreError::WitnessVerificationFailed);
        }
    }

    let post_state = super::inner::apply_block_with_vm(&reconstructed, block, chain_id, vm)?;

    let updates: Vec<LeafUpdate<'_>> = witness
        .proofs
        .iter()
        .map(|(addr, account_proof)| LeafUpdate {
            address: addr,
            pre: account_proof.account(),
            proof: &account_proof.proof,
            post: post_state.balances.get(addr).cloned().unwrap_or_default(),
        })
        .collect();
    let computed = SparseMerkleTrie::root_after_updates(parent_state_root, &updates)?;

    if block.index == 0 && block.state_root == [0u8; 32] {
        return Ok(());
    }
    if block.state_root != computed {
        return Err(CoreError::PostStateRootMismatch {
            expected: block.state_root,
            got: computed,
        });
    }
    if block.receipts_root != [0u8; 32] {
        let receipts_root = receipts_subroot(&post_state.receipts);
        if block.receipts_root != receipts_root {
            return Err(CoreError::ReceiptsRootMismatch {
                expected: block.receipts_root,
                got: receipts_root,
            });
        }
    }
    Ok(())
}
