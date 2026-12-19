//! # Block executor (ARCHITECT3 В§3.4, component 2)
//!
//! В«Validate + applyВ» for a single block, plus block *construction* paths
//! (genesis, grant, mining) that moved out of the facade in S1.5-P04.
//!
//! Checks in `validate_and_apply`:
//!
//! 0. size limits (invariant #7, P12 / BUG-S1-006): the serialized block and
//!    every signed transaction stay under `MAX_BLOCK_SIZE` / `MAX_TX_SIZE` вЂ”
//!    the wire-level limits now also hold for internally deserialized chains;
//! 1. position in the chain (`index`, `previous_hash`);
//! 2. header hash (`block.hash` over the serialized header);
//! 3. `consensus_version`;
//! 4. `tx_root` (merkle commitment to the transaction set);
//! 5. timestamp (MTP + future bound);
//! 6. proof of work and the retarget schedule for `block.target`;
//! 7. transaction signatures (with the opt-in grant-block exemption);
//! 8. state transition: coinbase emission, balances, nonces (`core::state`);
//! 9. `state_root` commitment вЂ” mandatory after genesis (invariant #19,
//!    SCIP-0002); zero roots only under the regtest opt-in flag;
//! 10. block gas limit (invariant #15, first enforced at Stage 1.5,
//!     ADR-0014): `sum(CallTx.gas_limit) <= BLOCK_GAS_LIMIT` before the
//!     state transition, plus the post-apply `sum(receipt.gas_used)` bound
//!     (S1.5-P15);
//! 11. `receipts_root` commitment (S1.5-FBP07, ADR-0016, invariant #18/#19
//!     extension): recompute the receipts SMT root and reject on mismatch;
//!     zero roots tolerated for genesis only.

use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{SystemTime, UNIX_EPOCH};

use strangecoin_core::aa::ACCOUNT_ABSTRACTION_CONSENSUS_VERSION;
use strangecoin_core::economics::fee_market::{
    next_base_fee, validate_block_fees, DEFAULT_BASE_FEE_FLOOR, FEE_MARKET_CONSENSUS_VERSION,
    TRANSFER_GAS_COST,
};
use strangecoin_core::economics::staking::STAKING_CONSENSUS_VERSION;
use strangecoin_core::mempool::MempoolTrait;
use strangecoin_core::state::{apply_block, compute_state_root, receipts_root, State};
use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::BLOCK_GAS_LIMIT;
use tracing::{debug, error, info, warn};

use super::blockchain_facade::Blockchain;
use super::consensus_manager::ConsensusPhase;
use crate::error::StrangecoinError;
use crate::GRANT_BLOCK_INDEX;

/// Everything a block is validated against besides its parent state.
pub struct BlockView<'a> {
    pub chain: &'a [Block],
    pub now: u64,
    pub allow_grant_blocks: bool,
    /// Legacy regtest opt-in (SCIP-0002 / BUG-S1-002): accept blocks whose
    /// header carries a zero `state_root` (no commitment). Default `false` вЂ”
    /// mainnet/testnet always require a state commitment after genesis.
    pub allow_zero_state_root: bool,
    pub expected_consensus_version: u32,
    pub phase: ConsensusPhase,
    /// Network the block is validated for (BUG-S1-004): every tx must carry
    /// this `chain_id`, and the coinbase reward schedule follows it.
    pub chain_id: u32,
    /// Contract code registry available to `Create`/`Call` execution
    /// (S1.5-P14): address в†’ WASM bytecode, reconstructed from the chain.
    pub codes: Option<&'a HashMap<String, Vec<u8>>>,
}

impl<'a> BlockView<'a> {
    pub fn new(
        chain: &'a [Block],
        now: u64,
        allow_grant_blocks: bool,
        expected_consensus_version: u32,
        chain_id: u32,
    ) -> Self {
        Self {
            chain,
            now,
            allow_grant_blocks,
            allow_zero_state_root: false,
            expected_consensus_version,
            phase: ConsensusPhase::Pow,
            chain_id,
            codes: None,
        }
    }

    pub fn with_phase(mut self, phase: ConsensusPhase) -> Self {
        self.phase = phase;
        self
    }

    pub fn with_allow_zero_state_root(mut self, allow: bool) -> Self {
        self.allow_zero_state_root = allow;
        self
    }

    pub fn with_codes(mut self, codes: &'a HashMap<String, Vec<u8>>) -> Self {
        self.codes = Some(codes);
        self
    }

    pub fn next(
        chain: &'a [Block],
        allow_grant_blocks: bool,
        expected_consensus_version: u32,
        chain_id: u32,
    ) -> Self {
        Self::new(
            chain,
            now_secs(),
            allow_grant_blocks,
            expected_consensus_version,
            chain_id,
        )
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Validate `block` against `parent_state` and `view.chain`, then apply it.
pub fn validate_and_apply(
    parent_state: &State,
    block: &Block,
    view: &BlockView<'_>,
) -> Result<State, StrangecoinError> {
    // BF-S4-P04: OTel correlation span; the key is the canonical block hash,
    // so replay and live adoption of the same block share a trace id.
    let _span = tracing::info_span!(
        "block_executor.apply",
        trace_id = %crate::trace_id("block", &block.hash),
        height = block.index,
    )
    .entered();
    // Invariant #7 / P12 (BUG-S1-006): bound block and per-transaction sizes
    // before any other validation. Wire parsing already enforces these limits,
    // but a `ChainSnapshot` deserialized and adopted through `adopt_candidate`
    // must not bypass them at the validation layer.
    let block_size = strangecoin_core::serialize::serialize_block(block).len();
    if block_size > crate::network::protocol::MAX_BLOCK_SIZE {
        warn!(
            block_index = block.index,
            block_size,
            limit = crate::network::protocol::MAX_BLOCK_SIZE,
            "Block size limit exceeded"
        );
        return Err(StrangecoinError::SizeLimitExceeded("block"));
    }
    for tx in &block.transactions {
        let tx_size = strangecoin_core::serialize::serialize_transaction_signed(tx).len();
        if tx_size > crate::network::protocol::MAX_TX_SIZE {
            warn!(
                block_index = block.index,
                tx_size,
                limit = crate::network::protocol::MAX_TX_SIZE,
                "Transaction size limit exceeded"
            );
            return Err(StrangecoinError::SizeLimitExceeded("transaction"));
        }
    }

    validate_position(block, view.chain)?;

    let computed_hash = hex::encode(strangecoin_core::serialize::block_hash(block));
    if block.hash != computed_hash {
        return Err(invalid(
            block,
            format!(
                "header hash mismatch: stored {}, computed {}",
                block.hash, computed_hash
            ),
        ));
    }

    if matches!(view.phase, ConsensusPhase::Pos) {
        return Err(invalid(
            block,
            "PoS validation phase is not active until Stage 7",
        ));
    }
    if block.consensus_version != view.expected_consensus_version {
        return Err(invalid(
            block,
            format!(
                "consensus_version mismatch: got {}, expected {}",
                block.consensus_version, view.expected_consensus_version
            ),
        ));
    }

    strangecoin_core::consensus::validate_tx_root(block)?;
    strangecoin_core::consensus::validate_timestamp(block, view.chain, view.now)?;

    // S5-core-P04 (ADR-0040 §1/§4): sealed/reveal transactions activate at
    // `consensus_version >= 4`, and a reveal must open a real sealed carrier
    // committed exactly at `sealed_height` (no earlier reveal, no duplicate).
    // Content-level decrypt failures remain inside the state transition
    // (honest `SealedInvalid` receipt), not a block rejection.
    let encrypted_active = view.expected_consensus_version
        >= strangecoin_core::mempool::encrypted::ENCRYPTED_MEMPOOL_CONSENSUS_VERSION;
    if !encrypted_active
        && block
            .transactions
            .iter()
            .any(|tx| tx.is_sealed() || tx.is_reveal())
    {
        return Err(invalid(
            block,
            "sealed/reveal transactions require SCIP-5 activation (consensus_version >= 4)",
        ));
    }
    if encrypted_active {
        validate_reveal_linkage(block, view.chain)?;
    }

    // S5-core-P05 (ADR-0041 §1): EntryPoint 0x08 bundles activate at
    // `consensus_version >= 5` via SCIP-6. A block carrying an EntryPoint call
    // before activation is rejected at consensus level (fail-closed).
    let aa_active = view.expected_consensus_version >= ACCOUNT_ABSTRACTION_CONSENSUS_VERSION;
    if !aa_active
        && block
            .transactions
            .iter()
            .any(|tx| matches!(tx, Transaction::Call(call) if call.to == "0x08"))
    {
        return Err(invalid(
            block,
            "EntryPoint 0x08 calls require SCIP-6 activation (consensus_version >= 5)",
        ));
    }

    // S5-core-P07 (ADR-0042): validator deposits are unknown before SCIP-7.
    let staking_active = view.expected_consensus_version >= STAKING_CONSENSUS_VERSION;
    if !staking_active
        && block
            .transactions
            .iter()
            .any(|tx| matches!(tx, Transaction::ValidatorDeposit(_)))
    {
        return Err(invalid(
            block,
            "validator deposits require SCIP-7 activation (consensus_version >= 6)",
        ));
    }

    if block.index > 0 {
        strangecoin_core::consensus::validate_difficulty(block)?;
        validate_target(block, view.chain)?;
    }

    let is_opt_in_grant_block = view.allow_grant_blocks && block.index == GRANT_BLOCK_INDEX;
    if !is_opt_in_grant_block {
        for tx in &block.transactions {
            // Invariant #10 / BUG-S1-004: a block may only carry transactions
            // of the network this node validates. The state machine repeats
            // the check; failing early here gives a block-scoped error.
            if tx.chain_id() != view.chain_id {
                return Err(StrangecoinError::InvalidChainId {
                    expected: view.chain_id,
                    got: tx.chain_id(),
                });
            }
            strangecoin_core::consensus::verify_transaction(tx)?;
        }
    }

    // S5-core-P03 / ADR-0039: the header base fee must be the deterministic
    // successor of the parent's. Parent gas usage comes from the parent
    // state's receipts (recomputed by apply); no header `gas_used` field and
    // no clock/RNG. Fail closed when an active-fee parent has no receipt
    // source (e.g. a snapshot import without replayable history).
    let fee_active = view.expected_consensus_version >= FEE_MARKET_CONSENSUS_VERSION;
    if block.index > 0 {
        let parent = view
            .chain
            .last()
            .ok_or_else(|| invalid(block, "fee validation has no parent block"))?;
        let parent_gas_used: u64 = parent_state
            .receipts
            .iter()
            .filter(|receipt| receipt.block_height == parent.index)
            .map(|receipt| receipt.gas_used)
            .sum();
        validate_block_fees(
            parent.base_fee_per_gas,
            parent_gas_used,
            block,
            BLOCK_GAS_LIMIT,
            strangecoin_core::economics::fee_market::DEFAULT_BASE_FEE_FLOOR,
            fee_active,
        )?;
    }

    // Invariant #15 / ADR-0014 (S1.5-P09): the block's total gas reservation
    // may not exceed the fixed block gas limit. Reserved gas is summed from
    // `Call` transactions (full `gas_limit` is held up-front) and `Create`
    // constructor budgets (S1.5-FBP04). Once SCIP-3 is active, transfers also
    // consume the fixed `TRANSFER_GAS_COST` (ADR-0039 В§3).
    enforce_block_gas_limit(&block.transactions, fee_active)?;

    let new_state = apply_and_execute(parent_state, block, view)?;

    // Invariant #15 (S1.5-P15): post-execution metering вЂ” the gas actually
    // burned by the block's receipts may not exceed the limit either.
    // Per-tx `gas_used <= gas_limit` makes this implied by the reservation
    // check above; it is enforced explicitly so a metering bug cannot
    // silently overshoot.
    enforce_receipt_gas_limit(&new_state.receipts)?;

    // Invariant #19 / SCIP-0002 (BUG-S1-002): every non-genesis block must
    // commit to its post-state root. A zero root is tolerated only for
    // genesis or under the explicit regtest `allow_zero_state_root` opt-in.
    let computed_root = compute_state_root(&new_state.balances);
    if block.state_root == [0u8; 32] {
        let zero_allowed = block.index == 0 || view.allow_zero_state_root;
        if !zero_allowed {
            return Err(invalid(
                block,
                "state root is zero but a state commitment is required",
            ));
        }
    } else if block.state_root != computed_root {
        return Err(invalid(
            block,
            format!(
                "state root mismatch: stored {:x?}, computed {:x?}",
                block.state_root, computed_root
            ),
        ));
    }

    // Invariant #18/#19 extension (S1.5-FBP07, ADR-0016): every block must
    // commit to the SMT root of its receipts. A zero root is tolerated only
    // for genesis (build-time constant; light-client proofs against the
    // genesis header root are out of scope вЂ” genesis is trusted by pinned
    // hash, same as its zero state_root).
    let computed_receipts_root = receipts_root(&new_state.receipts);
    if block.receipts_root == [0u8; 32] {
        if block.index != 0 {
            return Err(invalid(
                block,
                "receipts root is zero but a receipts commitment is required",
            ));
        }
    } else if block.receipts_root != computed_receipts_root {
        return Err(invalid(
            block,
            format!(
                "receipts root mismatch: stored {:x?}, computed {:x?}",
                block.receipts_root, computed_receipts_root
            ),
        ));
    }

    Ok(new_state)
}

/// Invariant #15 (ADR-0014): reject blocks whose summed gas reservations
/// exceed [`strangecoin_core::vm::BLOCK_GAS_LIMIT`].
///
/// `Call` reserves its full `gas_limit` up-front; `Create` reserves its
/// constructor budget since S1.5-FBP04 (`gas_limit = 0` legacy deploys
/// reserve nothing); `Transfer` carries no gas. Actual execution metering
/// is checked post-apply by [`enforce_receipt_gas_limit`] (S1.5-P15).
pub(crate) fn enforce_block_gas_limit(
    transactions: &[Transaction],
    fee_active: bool,
) -> Result<(), StrangecoinError> {
    let total: u64 = transactions
        .iter()
        .map(|tx| match tx {
            Transaction::Call(call) => call.gas_limit,
            Transaction::Create(create) => create.gas_limit,
            Transaction::Transfer(tx) => {
                if fee_active && !tx.is_coinbase {
                    TRANSFER_GAS_COST
                } else {
                    0
                }
            }
            // S5-core-P04: a carrier reserves no execution gas at inclusion;
            // the reveal reserves the opened inner budget (declared open
            // `gas_limit`, bound to the inner transaction by `verify_reveal`).
            Transaction::Sealed(_) => 0,
            Transaction::Reveal(reveal) => reveal.open.gas_limit,
            // S5-core-P07: deposits are gas-free bookkeeping (ADR-0042).
            Transaction::ValidatorDeposit(_) => 0,
        })
        .sum();
    if total > strangecoin_core::vm::BLOCK_GAS_LIMIT {
        return Err(StrangecoinError::BlockGasLimitExceeded {
            total,
            limit: strangecoin_core::vm::BLOCK_GAS_LIMIT,
        });
    }
    Ok(())
}

/// Invariant #15 (S1.5-P15): reject blocks whose receipts burned more gas
/// in aggregate than [`strangecoin_core::vm::BLOCK_GAS_LIMIT`].
pub(crate) fn enforce_receipt_gas_limit(
    receipts: &[strangecoin_core::vm::Receipt],
) -> Result<(), StrangecoinError> {
    let total: u64 = receipts.iter().map(|receipt| receipt.gas_used).sum();
    if total > strangecoin_core::vm::BLOCK_GAS_LIMIT {
        return Err(StrangecoinError::BlockGasLimitExceeded {
            total,
            limit: strangecoin_core::vm::BLOCK_GAS_LIMIT,
        });
    }
    Ok(())
}

/// State transition of `block`: with the `vm-wasm` feature, `Create`/`Call`
/// transactions execute through a wasmi executor seeded from `view.codes`
/// (S1.5-P14) and every transaction produces a receipt; without the feature
/// (light node) the transfer-only path rejects contract transactions.
fn apply_and_execute(
    parent_state: &State,
    block: &Block,
    view: &BlockView<'_>,
) -> Result<State, StrangecoinError> {
    #[cfg(feature = "vm-wasm")]
    {
        let mut executor = strangecoin_vm_wasm::WasmiExecutor::new();
        if let Some(codes) = view.codes {
            for (address, wasm) in codes {
                executor.insert_code(address, wasm.clone());
            }
        }
        Ok(strangecoin_core::state::apply_block_with_vm(
            parent_state,
            block,
            view.chain_id,
            &mut executor,
        )?)
    }
    #[cfg(not(feature = "vm-wasm"))]
    {
        let _ = view;
        Ok(apply_block(parent_state, block, view.chain_id)?)
    }
}

/// Reconstruct the contract code registry from a chain's `Create`
/// transactions (S1.5-P14, invariant #1 style): deterministic, wire-independent.
pub(crate) fn codes_from_chain(chain: &[Block], chain_id: u32) -> HashMap<String, Vec<u8>> {
    let mut codes = HashMap::new();
    for block in chain {
        collect_block_codes(block, chain_id, &mut codes);
    }
    codes
}

/// Merge the `Create` codes of one block into `codes`.
pub(crate) fn collect_block_codes(
    block: &Block,
    chain_id: u32,
    codes: &mut HashMap<String, Vec<u8>>,
) {
    for tx in &block.transactions {
        if let Transaction::Create(create) = tx {
            if let Ok(address) = strangecoin_core::address::derive_contract_address(
                &create.from,
                create.nonce,
                chain_id,
            ) {
                codes.insert(address, create.init_code.clone());
            }
        }
    }
}

/// S5-core-P04 (ADR-0040 §4): node-side chain-view checks for reveals.
/// The pure core verifies the commitment, AEAD tag, delay and inner bindings;
/// this layer additionally proves that the referenced carrier was actually
/// committed at `sealed_height`, matches the reveal's open part/ciphertext,
/// and has not been revealed before.
fn validate_reveal_linkage(block: &Block, chain: &[Block]) -> Result<(), StrangecoinError> {
    let mut seen_in_block: HashSet<[u8; 32]> = HashSet::new();
    for tx in &block.transactions {
        let Transaction::Reveal(reveal) = tx else {
            continue;
        };
        if !seen_in_block.insert(reveal.sealed_txid) {
            return Err(invalid(
                block,
                "duplicate reveal for one sealed carrier in the same block",
            ));
        }
        if block.index
            < reveal
                .sealed_height
                .saturating_add(strangecoin_core::mempool::encrypted::SEALED_REVEAL_DELAY)
        {
            return Err(invalid(
                block,
                "reveal included before SEALED_REVEAL_DELAY elapsed",
            ));
        }
        for prior in chain {
            for ptx in &prior.transactions {
                if let Transaction::Reveal(pr) = ptx {
                    if pr.sealed_txid == reveal.sealed_txid {
                        return Err(invalid(block, "sealed carrier was already revealed"));
                    }
                }
            }
        }
        let Some(carrier_block) = chain.iter().find(|b| b.index == reveal.sealed_height) else {
            return Err(invalid(
                block,
                "reveal references a sealed_height outside the chain view",
            ));
        };
        let carrier = carrier_block.transactions.iter().find(|ctx| match ctx {
            Transaction::Sealed(sealed) => {
                strangecoin_core::serialize::txid(ctx) == reveal.sealed_txid
                    && sealed.open == reveal.open
                    && sealed.ciphertext == reveal.ciphertext
            }
            _ => false,
        });
        if carrier.is_none() {
            return Err(invalid(
                block,
                "reveal does not match a committed sealed carrier",
            ));
        }
    }
    Ok(())
}

fn validate_position(block: &Block, chain: &[Block]) -> Result<(), StrangecoinError> {
    if block.index == 0 {
        if !chain.is_empty() {
            return Err(invalid(block, "genesis block applied on a non-empty chain"));
        }
        if block.previous_hash != "0".repeat(64) {
            return Err(invalid(block, "genesis previous_hash must be 64 zeroes"));
        }
        return Ok(());
    }

    let parent = chain
        .last()
        .ok_or_else(|| invalid(block, "parent block is missing"))?;
    // S3-P13: compare against the parent's real height, not `chain.len()`.
    // A snapshot-bootstrapped chain starts at `chain_base > 0`, so position
    // в‰  height; `parent.index + 1` is equivalent for genesis-based chains
    // (position i always holds height i) and correct for partial ones.
    if block.index != parent.index + 1 {
        return Err(invalid(
            block,
            format!(
                "index {} does not follow parent height {}",
                block.index, parent.index
            ),
        ));
    }
    if block.previous_hash != parent.hash {
        return Err(invalid(
            block,
            format!(
                "previous_hash {} does not match parent hash {}",
                block.previous_hash, parent.hash
            ),
        ));
    }
    Ok(())
}

fn validate_target(block: &Block, chain: &[Block]) -> Result<(), StrangecoinError> {
    if block
        .index
        .is_multiple_of(crate::consensus::RETARGET_INTERVAL)
    {
        let expected = hex::encode(strangecoin_core::consensus::compute_target(chain));
        if block.target != expected {
            return Err(invalid(
                block,
                format!(
                    "target {} at retarget height, expected {}",
                    block.target, expected
                ),
            ));
        }
        return Ok(());
    }

    let parent = chain
        .last()
        .ok_or_else(|| invalid(block, "parent block is missing"))?;
    if block.target != parent.target {
        return Err(invalid(
            block,
            format!(
                "target {} changed outside a retarget height, expected {}",
                block.target, parent.target
            ),
        ));
    }
    Ok(())
}

fn invalid(block: &Block, reason: impl std::fmt::Display) -> StrangecoinError {
    let message = format!("block {}: {}", block.index, reason);
    warn!(block_index = block.index, reason = %reason, "Block rejected");
    StrangecoinError::InvalidBlock(message)
}

// ---------------------------------------------------------------------------
// Blockchain construction / mining (S1.5-P04: moved from blockchain_facade)
// ---------------------------------------------------------------------------

impl Blockchain {
    pub(crate) fn create_genesis_block(&mut self) {
        let genesis_transaction =
            Transaction::coinbase("genesis", "initial_wallet_address", 10000, self.chain_id);
        let mut genesis_block = Block {
            scip_signals: 0,
            base_fee_per_gas:
                strangecoin_core::economics::fee_market::REGTEST_INITIAL_BASE_FEE_PER_GAS,
            index: 0,
            timestamp: 0,
            transactions: vec![genesis_transaction],
            previous_hash: "0".repeat(64),
            hash: String::new(),
            nonce: 0,
            target: "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff".to_string(),
            consensus_version: self.rules.expected_version(0),
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        genesis_block.tx_root =
            strangecoin_core::serialize::compute_tx_root(&genesis_block.transactions);
        genesis_block.hash = self.calculate_hash(&genesis_block);

        let pre_state =
            super::state_cache::capture_pre_state(self.balances.accounts(), &genesis_block);
        let applied = {
            let view = BlockView::new(
                &[],
                now_secs(),
                self.allow_grant_blocks,
                self.rules.expected_version(0),
                self.chain_id,
            )
            .with_phase(self.rules.phase_at(0));
            validate_and_apply(&State::new(), &genesis_block, &view)
        };
        match applied {
            Ok(new_state) => {
                if !pre_state.is_empty() {
                    self.pending_state_history
                        .push(super::state_cache::PendingHistory {
                            height: 0,
                            accounts: pre_state,
                        });
                }
                self.chain.push(genesis_block);
                self.receipts = new_state.receipts.clone();
                self.balances.commit(new_state);
                self.total_work = strangecoin_core::consensus::cumulative_work(&self.chain);
            }
            Err(e) => {
                error!(error = %e, "РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРёРјРµРЅРёС‚СЊ РіРµРЅРµР·РёСЃ-Р±Р»РѕРє");
                return;
            }
        }
        info!("РЎРѕР·РґР°РЅРёРµ РіРµРЅРµР·РёСЃ-Р±Р»РѕРєР° Р·Р°РІРµСЂС€РµРЅРѕ");
    }

    /// Install genesis on an empty chain (fresh DB or wire-deserialize path).
    pub(crate) fn create_grant_block(&mut self, wallet_address: &str, amount: u64) {
        let previous_block = self.chain.last().unwrap().clone();
        let height = previous_block.index + 1;
        let coinbase = Transaction::coinbase("coinbase", wallet_address, 0, self.chain_id);
        let transfer = Transaction::transfer(
            "initial_wallet_address",
            wallet_address,
            amount,
            0,
            self.chain_id,
        );
        let mut block = Block {
            scip_signals: 0,
            base_fee_per_gas: previous_block.base_fee_per_gas,
            index: height,
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            transactions: vec![coinbase, transfer],
            previous_hash: previous_block.hash.clone(),
            hash: String::new(),
            nonce: 0,
            target: previous_block.target.clone(),
            consensus_version: self.rules.expected_version(height),
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);

        // BUG-S1-002 / SCIP-0002: grant blocks commit to their post-state
        // root like any other block. S1.5-FBP07: same for the receipts root.
        let parent_state = self.balances.to_state();
        let post = apply_block(&parent_state, &block, self.chain_id).map_err(|e| {
            error!(error = %e, "Grant block transactions do not apply to the state");
        });
        match post {
            Ok(post) => {
                block.state_root = compute_state_root(&post.balances);
                block.receipts_root = receipts_root(&post.receipts);
            }
            Err(_) => return,
        }
        block.hash = self.calculate_hash(&block);

        // S3-P07 `state_history`: pre-apply snapshot for the grant height.
        let pre_state = super::state_cache::capture_pre_state(&parent_state.balances, &block);
        let applied = {
            let view = self.view_for(height);
            validate_and_apply(&parent_state, &block, &view)
        };
        match applied {
            Ok(new_state) => {
                if !pre_state.is_empty() {
                    self.pending_state_history
                        .push(super::state_cache::PendingHistory {
                            height,
                            accounts: pre_state,
                        });
                }
                self.chain.push(block);
                self.receipts = new_state.receipts.clone();
                self.balances.commit(new_state);
                self.total_work = strangecoin_core::consensus::cumulative_work(&self.chain);
                info!(from = "initial_wallet_address", to = %wallet_address, amount, "РЎРѕР·РґР°РЅ Р±Р»РѕРє РїРµСЂРІРёС‡РЅРѕР№ СЌРјРёСЃСЃРёРё");
            }
            Err(e) => {
                error!(error = %e, "РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРёРјРµРЅРёС‚СЊ Р±Р»РѕРє РїРµСЂРІРёС‡РЅРѕР№ СЌРјРёСЃСЃРёРё Рє СЃРѕСЃС‚РѕСЏРЅРёСЋ");
            }
        }
    }

    pub(crate) fn grant_initial_balance_to_first_wallet(
        &mut self,
        wallet_address: &str,
    ) -> Result<bool, StrangecoinError> {
        if !self.allow_grant_blocks {
            warn!("Grant blocks are disabled (allow_grant_blocks = false)");
            return Err(StrangecoinError::GrantBlocksDisabled);
        }
        // Genesis-only gate: exactly one block AND it must be the real
        // genesis (S3-P13: a snapshot-bootstrapped chain can also have
        // len 1 вЂ” its tip block at height H вЂ” and must never grant).
        if self.chain.len() != 1 || self.chain[0].index != 0 {
            return Ok(false);
        }
        if self.balances.contains_key(wallet_address) {
            return Ok(false);
        }
        let is_first_wallet =
            self.balances.len() == 1 && self.balances.contains_key("initial_wallet_address");
        if !is_first_wallet {
            return Ok(false);
        }
        let amount = match self.balances.get("initial_wallet_address") {
            Some(a) if a.balance() > 0 => a.balance(),
            _ => return Ok(false),
        };
        self.create_grant_block(wallet_address, amount);
        info!(wallet = %wallet_address, amount, "РџРµСЂРІРѕРјСѓ РєРѕС€РµР»СЊРєСѓ РЅР°С‡РёСЃР»РµРЅ РїРµСЂРІРѕРЅР°С‡Р°Р»СЊРЅС‹Р№ Р±Р°Р»Р°РЅСЃ");
        Ok(true)
    }

    /// S4-core-P04: deterministic pre-funding for the local devnet.
    ///
    /// Allocates `amount` to every address in `addresses` with a single
    /// synthetic grant block at height 1. Unlike [`Self::create_grant_block`]
    /// the timestamp is injected (`height Г— fixed_delta`), so two fresh
    /// devnets produce byte-identical blocks вЂ” required by the determinism KР“.
    /// The existing `allow_grant_blocks` height-1 exemption covers the
    /// unsigned transfers; no consensus rule is touched (regtest only).
    pub(crate) fn create_devnet_prefund_block(
        &mut self,
        addresses: &[String],
        amount: u64,
        timestamp: u64,
    ) -> Result<(), StrangecoinError> {
        use strangecoin_core::consensus::CHAIN_ID_REGTEST;
        use strangecoin_core::serialize::compute_tx_root;

        if self.chain_id != CHAIN_ID_REGTEST {
            return Err(StrangecoinError::ConfigError(
                "devnet pre-funding is regtest-only (chain_id 3)".into(),
            ));
        }
        if !self.allow_grant_blocks {
            return Err(StrangecoinError::GrantBlocksDisabled);
        }
        if self.chain.len() != 1 || self.chain[0].index != 0 {
            return Err(StrangecoinError::ConfigError(
                "devnet pre-funding requires a genesis-only chain (no snapshot fork)".into(),
            ));
        }
        if addresses.is_empty() || addresses.len() > 100 {
            return Err(StrangecoinError::ConfigError(
                "devnet pre-funding needs 1..=100 distinct addresses".into(),
            ));
        }
        let mut unique = std::collections::BTreeSet::new();
        for address in addresses {
            if !unique.insert(address.as_str()) {
                return Err(StrangecoinError::ConfigError(format!(
                    "duplicate devnet pre-fund address `{address}`"
                )));
            }
        }
        let total =
            amount
                .checked_mul(addresses.len() as u64)
                .ok_or(StrangecoinError::ConfigError(
                    "devnet pre-fund amount overflow".into(),
                ))?;
        let available = self
            .balances
            .get("initial_wallet_address")
            .map(|a| a.balance())
            .unwrap_or(0);
        if available < total {
            return Err(StrangecoinError::InsufficientBalance {
                available,
                required: total,
            });
        }

        let previous = self.chain.last().expect("genesis-only chain").clone();
        let height = previous.index + 1;
        let mut transactions = vec![Transaction::coinbase("coinbase", "miner", 0, self.chain_id)];
        for (index, address) in addresses.iter().enumerate() {
            transactions.push(Transaction::transfer(
                "initial_wallet_address",
                address,
                amount,
                index as u64,
                self.chain_id,
            ));
        }
        let mut block = Block {
            scip_signals: 0,
            base_fee_per_gas: previous.base_fee_per_gas,
            index: height,
            timestamp,
            transactions,
            previous_hash: previous.hash.clone(),
            hash: String::new(),
            nonce: 0,
            target: previous.target.clone(),
            consensus_version: self.rules.expected_version(height),
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        block.tx_root = compute_tx_root(&block.transactions);
        let parent_state = self.balances.to_state();
        let post = apply_block(&parent_state, &block, self.chain_id).map_err(|err| {
            StrangecoinError::InvalidBlock(format!("devnet pre-fund block does not apply: {err}"))
        })?;
        block.state_root = compute_state_root(&post.balances);
        block.receipts_root = receipts_root(&post.receipts);
        block.hash = self.calculate_hash(&block);
        self.commit_block(&block)?;
        info!(
            height,
            accounts = addresses.len(),
            amount,
            "devnet pre-fund block committed"
        );
        Ok(())
    }

    pub(crate) fn commit_block(&mut self, block: &Block) -> Result<(), StrangecoinError> {
        let parent_state = self.balances.to_state();
        // S3-P07 `state_history`: snapshot the accounts this block will
        // touch BEFORE the apply; persisted by the `save_state` that
        // follows every commit.
        let pre_state = super::state_cache::capture_pre_state(&parent_state.balances, block);
        let new_state = {
            let view = self.view_for(block.index);
            validate_and_apply(&parent_state, block, &view)?
        };
        if !pre_state.is_empty() {
            self.pending_state_history
                .push(super::state_cache::PendingHistory {
                    height: block.index,
                    accounts: pre_state,
                });
        }
        self.receipts = new_state.receipts.clone();
        self.balances.commit(new_state);
        collect_block_codes(block, self.chain_id, &mut self.codes);
        for tx in &block.transactions {
            if !tx.is_coinbase() {
                let id = strangecoin_core::serialize::txid(tx);
                self.mempool.remove(&id);
                // S5-core-P04: committed sealed carriers/reveals leave the
                // encrypted pool (chain itself is now the source of truth).
                if tx.is_sealed() {
                    self.encrypted_pool.remove_envelope(&id);
                }
                if let Transaction::Reveal(reveal) = tx {
                    self.encrypted_pool.remove_reveal(&reveal.sealed_txid);
                }
            }
        }
        self.chain.push(block.clone());
        self.total_work = strangecoin_core::consensus::cumulative_work(&self.chain);
        // S5-core-P01 (ADR-0037): a closed signaling window can finalize an
        // activation. Any frozen-window conflict (deep reorg across a
        // boundary) is fail-closed вЂ” the block stays committed but no
        // activation is derived from an inconsistent window.
        if let Err(e) = self.rules.advance_scip(&self.chain, self.chain_id) {
            tracing::warn!(
                target = "governance::scip",
                error = %e,
                height = block.index,
                "SCIP registry did not advance; closed window conflict"
            );
        }
        Ok(())
    }

    pub(crate) fn mine_block(
        &mut self,
        progress_tx: mpsc::Sender<String>,
        shutdown: &Arc<AtomicBool>,
    ) -> Option<Block> {
        info!("РќР°С‡Р°Р»Рѕ РјР°Р№РЅРёРЅРіР°");
        let previous_block = self.chain.last().unwrap().clone();
        let height = previous_block.index + 1;
        let fee_active = self.rules.expected_version(height) >= FEE_MARKET_CONSENSUS_VERSION;

        // S5-core-P04 (ADR-0040 §4): the trusted key holder releases reveals
        // for carriers whose `sealed_height + N` boundary has arrived. The
        // mining path itself only ever sees ciphertext carriers and already
        // released reveal transactions — never inner plaintext.
        if self.encrypted_mode {
            self.encrypted_pool
                .set_base_fee(previous_block.base_fee_per_gas);
            self.encrypted_pool.set_fee_active(fee_active);
            self.queue_due_reveals();
        }

        let have_plain = !self.mempool.is_empty();
        let have_encrypted = self.encrypted_mode && !self.encrypted_pool.is_empty();
        let aa_active =
            self.rules.expected_version(height) >= ACCOUNT_ABSTRACTION_CONSENSUS_VERSION;
        let have_userops = self.aa_mode
            && self.bundler_key.is_some()
            && aa_active
            && !self.userop_mempool.is_empty();
        if !have_plain && !have_encrypted && !have_userops {
            warn!("РќРµС‚ С‚СЂР°РЅР·Р°РєС†РёР№ РґР»СЏ РјР°Р№РЅРёРЅРіР°");
            let _ =
                progress_tx.send("РќРµС‚ С‚СЂР°РЅР·Р°РєС†РёР№ РґР»СЏ РјР°Р№РЅРёРЅРіР°".to_string());
            return None;
        }

        // Keep the ordering/floor input aligned with the header being built.
        self.mempool.set_base_fee(previous_block.base_fee_per_gas);
        self.mempool.set_fee_active(fee_active);
        let mut transactions: Vec<Transaction> = self.mempool.get_pending(1000);
        if self.encrypted_mode {
            // Deterministic order: plain txs (effective price), then sealed
            // carriers sorted by ciphertext-txid, then released reveals
            // sorted by commitment (ADR-0040 §5).
            let carrier_budget = 1000usize.saturating_sub(transactions.len());
            for sealed in self.encrypted_pool.pending_carriers(carrier_budget) {
                transactions.push(Transaction::Sealed(sealed));
            }
            let reveal_budget = 1000usize.saturating_sub(transactions.len());
            for reveal in self.encrypted_pool.ready_reveals(height, reveal_budget) {
                transactions.push(Transaction::Reveal(reveal));
            }
        }
        if let Some(plan) = self.plan_bundle_transaction(height) {
            transactions.push(plan.transaction);
        }
        if transactions.is_empty() {
            warn!("Р’СЃРµ pending_transactions СѓР¶Рµ РІРєР»СЋС‡РµРЅС‹ РІ Р±Р»РѕРєРё");
            let _ = progress_tx.send(
                "Р’СЃРµ pending_transactions СѓР¶Рµ РІРєР»СЋС‡РµРЅС‹ РІ Р±Р»РѕРєРё".to_string(),
            );
            return None;
        }

        let total_supply = self.balances.total_supply();
        // S5-core-P02: the authoritative gate is the registry-derived
        // consensus version; the pure core validator reads the same value
        // from the hash-committed header (ADR-0038 В§2).
        let tail_active = self.rules.expected_version(height)
            >= strangecoin_core::economics::emission::TAIL_EMISSION_CONSENSUS_VERSION;
        let coinbase_amount = crate::economics::emission::block_reward_at_height_with_gate(
            height,
            total_supply,
            self.chain_id,
            tail_active,
        );

        let miner_address = self
            .balances
            .keys()
            .next()
            .cloned()
            .unwrap_or_else(|| "miner".to_string());
        let coinbase_tx =
            Transaction::coinbase("coinbase", &miner_address, coinbase_amount, self.chain_id);

        let mut all_transactions = vec![coinbase_tx];
        all_transactions.extend(transactions);

        let block = self.mine_block_inner(
            previous_block,
            all_transactions,
            progress_tx.clone(),
            shutdown,
        );

        if let Some(block) = block {
            if let Err(e) = self.commit_block(&block) {
                error!(error = %e, "Failed to apply block to state");
                return None;
            }
            self.save_state();
            info!(block = ?block, "РњР°Р№РЅРёРЅРі Р·Р°РІРµСЂС€РµРЅ, Р±Р»РѕРє РґРѕР±Р°РІР»РµРЅ");
            let _ = progress_tx.send("РњР°Р№РЅРёРЅРі Р·Р°РІРµСЂС€РµРЅ".to_string());
            Some(block)
        } else {
            warn!("РњР°Р№РЅРёРЅРі РЅРµ СѓРґР°Р»СЃСЏ");
            let _ = progress_tx.send("РњР°Р№РЅРёРЅРі РЅРµ СѓРґР°Р»СЃСЏ".to_string());
            None
        }
    }

    /// S5-core-P04: plan the encrypted-pool contributions for a block being
    /// crafted at `height` (used by devnet instant mining, which bypasses
    /// `mine_block`). Deterministic: carriers sorted by commitment, then
    /// released reveals. Queues due reveals first (same boundary as mining).
    pub(crate) fn plan_encrypted_transactions(
        &mut self,
        height: u64,
        limit: usize,
    ) -> Vec<Transaction> {
        if !self.encrypted_mode {
            return Vec::new();
        }
        let next_height = self.chain.last().map(|b| b.index + 1).unwrap_or(0);
        if next_height == height {
            self.queue_due_reveals();
        }
        let mut out = Vec::new();
        for sealed in self.encrypted_pool.pending_carriers(limit) {
            out.push(Transaction::Sealed(sealed));
        }
        let budget = limit.saturating_sub(out.len());
        for reveal in self.encrypted_pool.ready_reveals(height, budget) {
            out.push(Transaction::Reveal(reveal));
        }
        out
    }

    /// S5-core-P04 (ADR-0040 §4): chain-derived reveal queue. Scans committed
    /// blocks for `Sealed` carriers whose `H + SEALED_REVEAL_DELAY` boundary
    /// is reached at the next height and asks the trusted key holder (or the
    /// injected test decryptor) to build the reveal. Idempotent: a carrier
    /// that already has a reveal in the chain or the pool is skipped.
    fn queue_due_reveals(&mut self) {
        let Some(decryptor) = self.encrypted_decryptor.clone() else {
            return;
        };
        let next_height = self.chain.last().map(|b| b.index + 1).unwrap_or(0);
        let mut revealed: HashSet<[u8; 32]> = HashSet::new();
        let mut pending: Vec<([u8; 32], u64, strangecoin_core::types::SealedTx)> = Vec::new();
        for block in &self.chain {
            for tx in &block.transactions {
                match tx {
                    Transaction::Sealed(sealed) => {
                        let id = strangecoin_core::serialize::txid(tx);
                        if block.index.saturating_add(
                            strangecoin_core::mempool::encrypted::SEALED_REVEAL_DELAY,
                        ) <= next_height
                        {
                            pending.push((id, block.index, sealed.clone()));
                        }
                    }
                    Transaction::Reveal(reveal) => {
                        revealed.insert(reveal.sealed_txid);
                    }
                    _ => {}
                }
            }
        }
        for (id, sealed_height, sealed) in pending {
            if revealed.contains(&id) || self.encrypted_pool.has_reveal(&id) {
                continue;
            }
            match decryptor.build_reveal(&sealed, sealed_height) {
                Ok(reveal) => {
                    let _ = self.encrypted_pool.insert_reveal(reveal);
                }
                Err(err) => {
                    warn!(
                        target = "mempool::encrypted",
                        error = %err,
                        sealed_height,
                        "trusted key holder could not reveal a sealed carrier"
                    );
                }
            }
        }
    }

    pub(crate) fn mine_block_inner(
        &self,
        previous_block: Block,
        transactions: Vec<Transaction>,
        progress_tx: mpsc::Sender<String>,
        shutdown: &Arc<AtomicBool>,
    ) -> Option<Block> {
        debug!("РќР°С‡Р°Р»Рѕ mine_block_inner");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mtp = crate::consensus::median_time_past(&self.chain, previous_block.index + 1);

        let target =
            if (previous_block.index + 1).is_multiple_of(crate::consensus::RETARGET_INTERVAL) {
                hex::encode(crate::consensus::compute_target(&self.chain))
            } else {
                previous_block.target.clone()
            };

        let height = previous_block.index + 1;
        // S5-core-P03: derive the header base fee from the parent, using the
        // parent's committed receipts for gas demand (no clock/RNG/I/O).
        let fee_active = self.rules.expected_version(height) >= FEE_MARKET_CONSENSUS_VERSION;
        let base_fee_per_gas = if fee_active {
            let parent_gas_used: u64 = self
                .receipts
                .iter()
                .filter(|receipt| receipt.block_height == previous_block.index)
                .map(|receipt| receipt.gas_used)
                .sum();
            next_base_fee(
                previous_block.base_fee_per_gas,
                parent_gas_used,
                BLOCK_GAS_LIMIT,
                DEFAULT_BASE_FEE_FLOOR,
            )
        } else {
            previous_block.base_fee_per_gas
        };
        let mut block = Block {
            scip_signals: 0,
            base_fee_per_gas,
            index: height,
            timestamp: now.max(mtp + 1),
            transactions,
            previous_hash: previous_block.hash.clone(),
            hash: String::new(),
            nonce: 0,
            target,
            consensus_version: self.rules.expected_version(height),
            state_root: [0u8; 32],
            tx_root: [0u8; 32],
            receipts_root: [0u8; 32],
        };
        block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);

        // BUG-S1-002 / SCIP-0002: mined blocks commit to their post-state
        // root; a zero root would now be rejected by validate_and_apply.
        // S1.5-P17: mine through the VM-aware executor вЂ” the transfer-only
        // path rejected mempool Create/Call transactions with
        // UnsupportedTxType, making contract transactions unminable.
        // S1.5-FBP07: the header also commits to the receipts SMT root вЂ”
        // set before the PoW loop so the sealed hash covers it.
        let parent_state = self.balances.to_state();
        let post = {
            let view = self.view_for(height);
            match apply_and_execute(&parent_state, &block, &view) {
                Ok(state) => state,
                Err(e) => {
                    error!(error = %e, "РњРµРјРїСѓР»-С‚СЂР°РЅР·Р°РєС†РёРё РЅРµ РїСЂРёРјРµРЅРёРмС‹ Рє СЃРѕСЃС‚РѕСЏРЅРиЮ");
                    return None;
                }
            }
        };
        block.state_root = compute_state_root(&post.balances);
        block.receipts_root = receipts_root(&post.receipts);

        let target_bytes = hex::decode(&block.target).expect("valid target hex");
        let mut target_arr = [0u8; 32];
        target_arr.copy_from_slice(&target_bytes);
        let target_u256 = crate::consensus::u256_from_bytes(&target_arr);

        let mut iteration_count = 0u64;
        loop {
            if shutdown.load(Ordering::Relaxed) {
                info!("Shutdown signal received, stopping mining");
                return None;
            }
            iteration_count += 1;
            let hash = self.calculate_hash(&block);

            let hash_bytes = hex::decode(&hash).expect("valid hash hex");
            let mut hash_arr = [0u8; 32];
            hash_arr.copy_from_slice(&hash_bytes);
            let hash_u256 = crate::consensus::u256_from_bytes(&hash_arr);

            if crate::consensus::u256_le(hash_u256, target_u256) {
                block.hash = hash;
                let _ = progress_tx.send(format!(
                    "РџРѕРґС…РѕРґСЏС‰РёР№ С…СЌС€ РЅР°Р№РґРµРЅ РїРѕСЃР»Рµ {} РёС‚РµСЂР°С†РёР№",
                    iteration_count
                ));
                return Some(block);
            }
            block.nonce += 1;
            if iteration_count.is_multiple_of(10000) {
                let _ = progress_tx.send(format!(
                    "РџСЂРѕРіСЂРµСЃСЃ РјР°Р№РЅРёРЅРіР°: {} РёС‚РµСЂР°С†РёР№",
                    iteration_count
                ));
            }
        }
    }

    /// Install genesis when the DB has no chain (fresh node).
    ///
    /// Regtest builds its own in-code genesis; mainnet/testnet load the
    /// network-specific genesis file and validate it against the committed
    /// expected hash (BUG-S1-004: the network comes from `Config.network_id`
    /// via `Blockchain::chain_id`).
    pub(crate) fn install_fresh_genesis(blockchain: &mut Blockchain) {
        let chain_id = blockchain.chain_id;

        let genesis_block = if crate::consensus::is_regtest(chain_id) {
            crate::consensus::regtest_genesis_block(blockchain.rules.expected_version(0))
        } else {
            let genesis_path =
                crate::consensus::genesis_file_for_chain(chain_id).unwrap_or_else(|| {
                    panic!("No genesis file configured for network_id {}", chain_id)
                });
            let block = crate::consensus::load_genesis(genesis_path.to_str().unwrap())
                .expect("Failed to load genesis from genesis file");
            let declared = block
                .transactions
                .first()
                .map(|tx| tx.chain_id())
                .unwrap_or(0);
            if declared != chain_id {
                panic!(
                    "Genesis network mismatch: {} declares chain_id {}, node runs {}",
                    genesis_path.display(),
                    declared,
                    chain_id
                );
            }
            block
        };

        if let Err(e) = crate::consensus::validate_genesis(&genesis_block, chain_id) {
            panic!("Genesis validation failed: {}", e);
        }
        blockchain.chain.push(genesis_block.clone());
        for tx in &genesis_block.transactions {
            if tx.sender() != "genesis" {
                if let Some(receiver) = tx.receiver() {
                    blockchain.balances.credit(receiver, tx.value());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use strangecoin_core::types::Transaction;
    use strangecoin_core::vm::BLOCK_GAS_LIMIT;

    use super::enforce_block_gas_limit;
    use crate::error::StrangecoinError;

    fn call_tx(gas_limit: u64) -> Transaction {
        Transaction::call("sc1from", "sc1to", Vec::new(), 0, gas_limit, 0, 3)
    }

    #[test]
    fn empty_block_has_no_gas_usage() {
        assert!(enforce_block_gas_limit(&[], false).is_ok());
    }

    #[test]
    fn transfers_and_creates_reserve_no_gas() {
        let txs = vec![
            Transaction::transfer("sc1a", "sc1b", 10, 0, 3),
            Transaction::create("sc1a", vec![0x00, 0x61, 0x73, 0x6d], Vec::new(), 0, 1, 3),
        ];
        assert!(enforce_block_gas_limit(&txs, false).is_ok());
    }

    #[test]
    fn block_at_gas_limit_is_accepted() {
        let txs = vec![call_tx(BLOCK_GAS_LIMIT / 2), call_tx(BLOCK_GAS_LIMIT / 2)];
        assert!(enforce_block_gas_limit(&txs, false).is_ok());
    }

    #[test]
    fn block_over_gas_limit_is_rejected() {
        let txs = vec![
            call_tx(BLOCK_GAS_LIMIT / 2),
            call_tx(BLOCK_GAS_LIMIT / 2 + 1),
        ];
        let err = enforce_block_gas_limit(&txs, false).expect_err("sum exceeds limit");
        assert!(matches!(
            err,
            StrangecoinError::BlockGasLimitExceeded { total, limit }
                if total == BLOCK_GAS_LIMIT + 1 && limit == BLOCK_GAS_LIMIT
        ));
    }

    #[test]
    fn single_tx_over_gas_limit_is_rejected() {
        let err = enforce_block_gas_limit(&[call_tx(BLOCK_GAS_LIMIT + 1)], false)
            .expect_err("over limit");
        assert!(matches!(
            err,
            StrangecoinError::BlockGasLimitExceeded { .. }
        ));
    }

    fn receipt(gas_used: u64) -> strangecoin_core::vm::Receipt {
        strangecoin_core::vm::Receipt {
            txid: [0u8; 32],
            gas_used,
            logs: Vec::new(),
            status: strangecoin_core::vm::TxStatus::Success,
            block_height: 1,
            tx_index: 0,
            value_transfers: Vec::new(),
        }
    }

    #[test]
    fn receipt_gas_at_limit_is_accepted() {
        let receipts = vec![receipt(BLOCK_GAS_LIMIT / 2), receipt(BLOCK_GAS_LIMIT / 2)];
        assert!(super::enforce_receipt_gas_limit(&receipts).is_ok());
    }

    #[test]
    fn receipt_gas_over_limit_is_rejected() {
        let receipts = vec![
            receipt(BLOCK_GAS_LIMIT / 2),
            receipt(BLOCK_GAS_LIMIT / 2 + 1),
        ];
        let err = super::enforce_receipt_gas_limit(&receipts).expect_err("sum exceeds limit");
        assert!(matches!(
            err,
            StrangecoinError::BlockGasLimitExceeded { total, limit }
                if total == BLOCK_GAS_LIMIT + 1 && limit == BLOCK_GAS_LIMIT
        ));
    }
}
