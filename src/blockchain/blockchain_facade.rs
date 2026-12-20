//! # Blockchain facade (ARCHITECT3 В§3.4, component 4+1)
//!
//! Two layers:
//!
//! * [`Blockchain`] вЂ” chain data (blocks, state cache, mempool, storage,
//!   consensus rules). Fields are `pub(crate)`: outside this module reach
//!   state only through [`BlockchainFacade`]. Heavy logic lives in sibling
//!   components (S1.5-P04): mining/genesis/grant in `block_executor`,
//!   migrations/storage in `state_cache`, fork-choice adoption in
//!   `chain_selector`, wire snapshot + serde in `chain_selector`
//!   ([`BlockchainDeserialize`]).
//! * [`BlockchainFacade`] вЂ” sole public entry point. Wraps
//!   `Arc<RwLock<Blockchain>>`, takes the lock per call.
//!
//! Fork choice: [`BlockchainFacade::adopt_candidate`] в†’
//! `chain_selector::try_adopt_candidate` (work в†’ timestamp в†’ hash).
//! Consensus rules: never resolved here; executor gets them via `BlockView`
//! from [`ConsensusManager`](super::consensus_manager::ConsensusManager).

use std::collections::HashMap;
use std::sync::{mpsc, Arc, RwLock};

use super::block_executor::{self, BlockView};
use super::chain_selector::ChainSelector;
use super::consensus_manager::ConsensusManager;
use super::state_cache::StateCache;
use crate::error::StrangecoinError;
use crate::events::{NodeEvent, REASON_REPLACED};
use crate::storage::{
    block_by_height_key, block_hash_index_key, codec, contract_storage_root_key,
    decode_tx_index_value, tx_index_key, tx_raw_key, Cf,
};
use crate::AccountState;
use strangecoin_core::state::compute_state_root;
use strangecoin_core::types::{Block, BlockHeader, ChainSnapshot, Transaction};

/// Chain data. Not part of the public API вЂ” use [`BlockchainFacade`].
#[derive(Clone)]
pub struct Blockchain {
    pub(crate) chain: Vec<Block>,
    pub(crate) balances: StateCache,
    pub(crate) difficulty: u32,
    pub(crate) mempool: crate::mempool::Mempool,
    pub(crate) storage: crate::storage::Storage,
    pub(crate) allow_grant_blocks: bool,
    pub(crate) allow_zero_state_root: bool,
    /// S4-core-P04 (devnet): enables the regtest-only instant-mining RPC seam.
    /// Never set by config or by the normal node path вЂ” only the devnet CLI
    /// opts in, and it is checked again at every use site.
    pub(crate) devnet_enabled: bool,
    pub(crate) total_work: strangecoin_core::consensus::U256,
    pub(crate) rules: ConsensusManager,
    /// Network this node validates (BUG-S1-004): propagated from
    /// `Config.network_id`; drives genesis, rewards and tx chain_id checks.
    pub(crate) chain_id: u32,
    /// Contract code registry (S1.5-P14): bech32 address в†’ WASM bytecode,
    /// reconstructed from the chain's `Create` transactions (invariant #1
    /// style) вЂ” never trusted from the wire.
    pub(crate) codes: HashMap<String, Vec<u8>>,
    /// Receipts of the most recently committed block (S1.5-P14, invariant
    /// #18): replaced wholesale on commit/adopt, never mutated in place.
    pub(crate) receipts: Vec<strangecoin_core::vm::Receipt>,
    /// Accounts as they exist in the `state` CF right now (S3-P07): the
    /// diff base for incremental saves вЂ” `save_state` writes only what
    /// differs from this snapshot and then refreshes it. Initialized from
    /// the loaded state at open, so restarts rewrite nothing.
    pub(crate) persisted_accounts: HashMap<String, AccountState>,
    /// Contract slots as they exist in the `contract_storage` CF (S3-P07
    /// diff base, same contract as [`Self::persisted_accounts`]).
    pub(crate) persisted_contract_storage: strangecoin_core::state::ContractStorageMap,
    /// `(sender, nonce) в†’ txid` of the mempool entries in the `mempool`
    /// CF (S3-P07 diff base): drives put-new / delete-mined deltas.
    pub(crate) persisted_mempool: HashMap<(String, u64), [u8; 32]>,
    /// Pre-apply account snapshots captured at commit/adoption, waiting
    /// for the next `save_state` to land in `state_history` (ADR-0024).
    pub(crate) pending_state_history: Vec<crate::blockchain::state_cache::PendingHistory>,
    /// S3-P12 (ADR-0025): height-window sweep config for `state_history`.
    /// Defaults to [`crate::storage::PruningConfig::default`]` at every
    /// construction site; production applies `Config::pruning_config()`
    /// through [`BlockchainFacade::set_pruning`] after open (the
    /// `set_allow_grant_blocks` precedent вЂ” the open-path save may sweep
    /// under the default window first, which is harmless: the trigger is
    /// idempotent and re-fires on the next boundary).
    pub(crate) pruning: crate::storage::PruningConfig,
    /// S5-core-P04 (`[mempool] encrypted_mode`): opt-in sealed pool. Default
    /// off — carriers are rejected with a typed error while disabled.
    pub(crate) encrypted_mode: bool,
    /// Trusted key holder (production v1) or a test mock (isolation proof).
    pub(crate) encrypted_decryptor: Option<Arc<dyn crate::mempool::encrypted::Decryptor>>,
    /// Sealed carriers + queued reveals (chain-derived timing only).
    pub(crate) encrypted_pool: crate::mempool::encrypted::EncryptedMempool,
    /// Node-level P2P announce hook for locally submitted sealed envelopes
    /// (installed by `run_async` when `net` is enabled; no-op in tests).
    pub(crate) sealed_announcer: Option<SealedAnnouncer>,
    /// S5-core-P05 (`[aa] bundler_enabled`): opt-in UserOp pool + bundler.
    /// Default off; SCIP-6 activation is still required at each height.
    pub(crate) aa_mode: bool,
    /// Separate UserOperation pool — never read by plain block assembly
    /// (candidate invariant #32).
    pub(crate) userop_mempool: crate::mempool::userop::UserOperationMempool,
    /// ADR-0032: no node-side deposit ledger. Solvency reads the on-chain
    /// paymaster contract storage (`blake3(agent)` -> `balance || pubkey`).
    /// Optional bundler signing key. Without one the bundler stays idle —
    /// no unsigned "system" transaction is ever fabricated.
    pub(crate) bundler_key: Option<secp256k1::SecretKey>,
}

impl Blockchain {
    /// Open storage for `port` via `state_cache::open_blockchain`.
    pub(crate) fn new(port: u16, chain_id: u32, storage: &crate::config::StorageConfig) -> Self {
        super::state_cache::open_blockchain(port, chain_id, storage)
    }

    pub(crate) fn view_for(&self, height: u64) -> BlockView<'_> {
        BlockView::new(
            &self.chain,
            block_executor::now_secs(),
            self.allow_grant_blocks,
            self.rules.expected_version(height),
            self.chain_id,
        )
        .with_phase(self.rules.phase_at(height))
        .with_allow_zero_state_root(self.allow_zero_state_root)
        .with_codes(&self.codes)
    }

    /// S5-core-P05: build and sign one EntryPoint bundle when the AA mode is
    /// enabled, SCIP-6 is active at `height` and a signing key is installed.
    /// The bundle is removed from the isolated pool by the caller on commit.
    pub(crate) fn plan_bundle_transaction(
        &mut self,
        height: u64,
    ) -> Option<crate::bundler::BundlePlan> {
        use strangecoin_core::aa::ACCOUNT_ABSTRACTION_CONSENSUS_VERSION;
        use strangecoin_core::mempool::MempoolTrait;

        if !self.aa_mode
            || self.rules.expected_version(height) < ACCOUNT_ABSTRACTION_CONSENSUS_VERSION
        {
            return None;
        }
        let key = self.bundler_key?;
        let ops = self
            .userop_mempool
            .get_pending(crate::bundler::BUNDLE_MAX_OPS);
        let secp = secp256k1::Secp256k1::new();
        let public = secp256k1::PublicKey::from_secret_key(&secp, &key);
        let from = crate::address::encode_address(&public, self.chain_id).ok()?;
        let base_fee = self
            .chain
            .last()
            .map(|tip| tip.base_fee_per_gas)
            .unwrap_or(0);
        let plan = crate::bundler::plan_bundle(
            ops,
            self.chain_id,
            self.balances.nonce(&from) + 1,
            base_fee,
            &key,
        )?;
        for id in &plan.ids {
            self.userop_mempool.remove(id);
        }
        Some(plan)
    }

    pub(crate) fn calculate_hash(&self, block: &Block) -> String {
        hex::encode(strangecoin_core::serialize::block_hash(block))
    }
}

/// Which pre-state reconstruction path the witness builder takes.
///
/// `Auto` is the production cascade; the explicit variants exist only for
/// deterministic equivalence checks and diagnostics (BF-S3-P04). Forcing
/// `Fresh` at a height other than the tip falls back to replay: only the
/// tip's pre-apply delta is rolled back in that mode.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WitnessBuildMode {
    Auto,
    Fresh,
    Windowed,
    Replay,
}

/// Deterministic counters of the reconstruction work behind one witness
/// build (BF-S3-P04). Pure diagnostics вЂ” no timing, no wall clock.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WitnessBuildStats {
    /// Number of blocks re-executed by the replay fallback.
    pub replayed_blocks: usize,
    /// Number of heights unwound from `state_history`.
    pub history_heights: usize,
    /// Number of `state_history` account rows read during the unwind.
    pub history_rows: usize,
}

/// Node-level announce hook signature for sealed envelopes (`SEALED_TX`
/// wire frame bytes). S5-core-P04.
pub type SealedAnnouncer = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// S5-core-P04: is this ciphertext commitment already committed in the chain
/// (as a sealed carrier or as the subject of an included reveal)? Replays of
/// committed commitments are rejected at admission (invariant #12 extension).
fn sealed_commitment_in_chain(chain: &[Block], txid: &[u8; 32]) -> bool {
    for block in chain {
        for tx in &block.transactions {
            if tx.is_sealed() && strangecoin_core::serialize::txid(tx) == *txid {
                return true;
            }
            if let Transaction::Reveal(reveal) = tx {
                if reveal.sealed_txid == *txid {
                    return true;
                }
            }
        }
    }
    false
}

/// Optional read-only paymaster policy snapshot for the MCP economy seam
/// (S5-mcp-P01, ADR-0029 amendment 15). Injected at wiring only when
/// `[paymaster] enabled`; the facade otherwise reports honest unavailability.
#[derive(Clone)]
pub struct PaymasterPolicySnapshot {
    pub config: crate::config::PaymasterConfig,
    pub quota: Arc<crate::storage::PaymasterQuota>,
}

/// Public entry point over `Arc<RwLock<Blockchain>>`.
///
/// Every method takes the lock itself; callers must never hold the lock across
/// a second facade call (RwLock is not re-entrant).
#[derive(Clone)]
pub struct BlockchainFacade {
    inner: Arc<RwLock<Blockchain>>,
    event_bus: Arc<crate::events::EventBus>,
    /// Shared across clones: a config+restart operation, never a live toggle.
    paymaster_policy: Arc<std::sync::RwLock<Option<PaymasterPolicySnapshot>>>,
}

impl BlockchainFacade {
    /// Open the port-based node database per `storage` (S3-P07: the
    /// config-driven `storage.path`; S4-res-P04: a leftover historical
    /// `<exe_dir>/blockchain_db_{port}` LevelDB directory is refused вЂ”
    /// convert it with v3.0.x tooling before upgrading).
    pub fn new(port: u16, chain_id: u32, storage: crate::config::StorageConfig) -> Self {
        Self {
            inner: Arc::new(RwLock::new(Blockchain::new(port, chain_id, &storage))),
            event_bus: Arc::new(crate::events::EventBus::new()),
            paymaster_policy: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn with_event_bus(
        port: u16,
        event_bus: Arc<crate::events::EventBus>,
        chain_id: u32,
        storage: crate::config::StorageConfig,
    ) -> Self {
        Self {
            inner: Arc::new(RwLock::new(Blockchain::new(port, chain_id, &storage))),
            event_bus,
            paymaster_policy: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn from_blockchain(bc: Blockchain) -> Self {
        Self {
            inner: Arc::new(RwLock::new(bc)),
            event_bus: Arc::new(crate::events::EventBus::new()),
            paymaster_policy: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    /// Open a standalone chain at `db_path` for `chain_id` (S2-P20
    /// shadow/staging replay, and the test-support constructor). Creates
    /// the directory, opens the RocksDB backend, loads whatever the
    /// directory already holds (genesis only on an empty database вЂ”
    /// S3-P07: a reused directory resumes instead of silently wiping),
    /// and wraps the chain вЂ” no port-based DB path, no event bus wiring.
    /// Validation is regtest-permissive (`allow_grant_blocks`/
    /// `allow_zero_state_root`) so replay tooling can exercise genesis
    /// and historical blocks; strict mainnet-rule staging configs are a
    /// Stage 4 CLI concern.
    pub fn open_local(db_path: &std::path::Path, chain_id: u32) -> Self {
        let storage =
            crate::storage::Storage::open_rocks(db_path).expect("Failed to open local DB");
        Self::open_local_with(db_path, chain_id, storage)
    }

    /// [`Self::open_local`] over a caller-supplied [`Storage`] (test
    /// engines вЂ” counting mocks inject an in-memory backend, `db_path`
    /// is unused there). Shared by `test_support`.
    pub(crate) fn open_local_with(
        db_path: &std::path::Path,
        chain_id: u32,
        storage: crate::storage::Storage,
    ) -> Self {
        let _ = db_path; // directory creation happens in `Storage::open_rocks`
        let mut bc = Blockchain {
            chain: vec![],
            balances: StateCache::new(),
            difficulty: 0,
            mempool: crate::mempool::Mempool::new(chain_id),
            storage,
            allow_grant_blocks: true,
            allow_zero_state_root: true,
            devnet_enabled: false,
            total_work: strangecoin_core::consensus::U256::default(),
            rules: ConsensusManager::new(),
            chain_id,
            codes: std::collections::HashMap::new(),
            receipts: Vec::new(),
            persisted_accounts: HashMap::new(),
            persisted_contract_storage: strangecoin_core::state::ContractStorageMap::new(),
            persisted_mempool: HashMap::new(),
            pending_state_history: Vec::new(),
            pruning: crate::storage::PruningConfig::default(),
            encrypted_mode: false,
            encrypted_decryptor: None,
            encrypted_pool: crate::mempool::encrypted::EncryptedMempool::new(chain_id),
            sealed_announcer: None,
            aa_mode: false,
            userop_mempool: crate::mempool::userop::UserOperationMempool::new(),
            bundler_key: None,
        };

        // Load-if-present (S3-P07): fresh databases take the historical
        // `create_genesis_block` path unchanged; a directory with data
        // resumes it (no save at open вЂ” first mutation persists).
        let loaded = super::state_cache::load_persisted_state(&bc.storage)
            .expect("Failed to load local DB state");
        bc.persisted_accounts = loaded.balances.clone().unwrap_or_default();
        bc.persisted_contract_storage = loaded.contract_storage.clone().unwrap_or_default();
        bc.persisted_mempool = loaded
            .mempool_txs
            .iter()
            .map(|tx| {
                (
                    (tx.sender().to_string(), tx.nonce()),
                    strangecoin_core::serialize::txid(tx),
                )
            })
            .collect();
        // Whole-field `balances` replacement lives in state_cache (balances
        // gate, BUG-S0-022) вЂ” both open paths funnel through the helper.
        super::state_cache::apply_loaded_accounts(&mut bc, &loaded);
        if let Some(chain) = loaded.chain {
            if !chain.is_empty() {
                // S3-P13: a snapshot-bootstrapped chain starts at height H > 0
                // вЂ” `chain[0]` is the imported tip block, not the network
                // genesis, so the genesis-hash check applies only to chains
                // that actually start at 0.
                if chain[0].index == 0 {
                    crate::consensus::validate_genesis(&chain[0], chain_id)
                        .expect("Genesis validation failed");
                }
                bc.chain = chain;
            }
        }
        if bc.chain.is_empty() {
            bc.create_genesis_block();
        }
        // S5-core-P01 (ADR-0037): same registry restore as the production
        // open path вЂ” persisted frozen windows stay authoritative, newer
        // complete windows are re-derived from this chain.
        let persisted = crate::storage::scip_registry::load(bc.storage.engine().as_ref())
            .expect("SCIP registry must load");
        let registry = crate::governance::registry_for_chain(&bc.chain, &persisted, chain_id)
            .expect("SCIP registry must be consistent with the loaded chain");
        bc.rules = ConsensusManager::with_registry(registry);

        bc.total_work = strangecoin_core::consensus::cumulative_work(&bc.chain);
        for tx in loaded.mempool_txs {
            let account = bc.balances.get(tx.sender()).unwrap_or_default();
            let _ = bc.mempool.insert(tx, &account);
        }
        bc.codes = block_executor::codes_from_chain(&bc.chain, chain_id);
        Self::from_blockchain(bc)
    }

    pub fn event_bus(&self) -> Arc<crate::events::EventBus> {
        Arc::clone(&self.event_bus)
    }

    /// S5-core-P02: publish the one-shot tail-emission activation event when
    /// the committed tip reaches the SCIP-4 activation height. The height
    /// comes from the registry (no wall clock); consumers dedup by height.
    fn publish_tail_activation_if_due(&self, height: u64) {
        let activated = self
            .scip_registry()
            .record_for(crate::governance::SCIP_TAIL_EMISSION)
            .is_some_and(|record| record.activation_height == height);
        if activated {
            self.event_bus
                .publish(crate::events::NodeEvent::TailEmissionActivated {
                    activation_height: height,
                });
        }
    }

    // ------------------------------------------------------------------ chain

    pub fn chain_len(&self) -> usize {
        self.inner.read().expect(BLOCKCHAIN_LOCK).chain.len()
    }

    pub fn tip(&self) -> Option<Block> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .chain
            .last()
            .cloned()
    }

    pub fn tip_hash(&self) -> String {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .chain
            .last()
            .map(|b| b.hash.clone())
            .unwrap_or_default()
    }

    pub fn chain_snapshot(&self) -> Vec<Block> {
        self.inner.read().expect(BLOCKCHAIN_LOCK).chain.clone()
    }

    pub fn chain_info(&self) -> Option<super::chain_selector::ChainInfo> {
        ChainSelector::chain_info(&self.inner.read().expect(BLOCKCHAIN_LOCK).chain)
    }

    pub fn total_work(&self) -> strangecoin_core::consensus::U256 {
        self.inner.read().expect(BLOCKCHAIN_LOCK).total_work
    }

    pub fn difficulty(&self) -> u32 {
        self.inner.read().expect(BLOCKCHAIN_LOCK).difficulty
    }

    /// Receipts of the most recently committed block (S1.5-P14, invariant
    /// #18). Empty right after a restart until the next commit/adopt вЂ”
    /// receipts are derived data, recomputed from the chain.
    pub fn tip_receipts(&self) -> Vec<strangecoin_core::vm::Receipt> {
        self.inner.read().expect(BLOCKCHAIN_LOCK).receipts.clone()
    }

    /// Network this node validates (`Config.network_id`, BUG-S1-004).
    pub fn chain_id(&self) -> u32 {
        self.inner.read().expect(BLOCKCHAIN_LOCK).chain_id
    }

    /// Shared handle to the persistence engine (S3-P13): snapshot export
    /// and tests read the raw CFs through the same `StorageEngine` the
    /// node writes with. The lock is held only for the `Arc` clone.
    pub fn storage_engine(&self) -> std::sync::Arc<dyn strangecoin_storage::StorageEngine> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .storage
            .engine()
            .clone()
    }

    pub fn push_block_unchecked(&self, block: Block) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).chain.push(block);
    }

    pub fn add_block(&self, block: Block) -> Result<(), StrangecoinError> {
        let mut guard = self.inner.write().expect(BLOCKCHAIN_LOCK);
        guard.commit_block(&block)?;
        drop(guard);
        self.save_state();
        Ok(())
    }

    /// РџРѕРґС‚РІРµСЂР¶РґС‘РЅ Р»Рё `tx` РІ РєР°РЅРѕРЅРёС‡РµСЃРєРѕР№ С†РµРїРѕС‡РєРµ. S3-P09: O(1) С‡РµСЂРµР·
    /// `txid в†’ (height, tx_index)` РёРЅРґРµРєСЃ вЂ” РїСЂРµР¶РЅРёР№ linear scan РїРѕ
    /// `chain` СѓРґР°Р»С‘РЅ.
    pub fn chain_contains_tx(&self, tx: &Transaction) -> bool {
        self.tx_location(&strangecoin_core::serialize::txid(tx))
            .is_some()
    }

    /// S3-P09: O(1) `txid в†’ (height, tx_index)` (point-get РІ `transactions`
    /// CF). `None` = tx РЅРµ РїРѕРґС‚РІРµСЂР¶РґС‘РЅ / РЅРµ РїСЂРѕРёРЅРґРµРєСЃРёСЂРѕРІР°РЅ.
    pub fn tx_location(&self, txid: &[u8; 32]) -> Option<(u64, u32)> {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let raw = guard
            .storage
            .engine()
            .get(Cf::Transactions, &tx_index_key(txid))
            .ok()
            .flatten()?;
        decode_tx_index_value(&raw)
    }

    /// РџРѕРґС‚РІРµСЂР¶РґС‘РЅРЅР°СЏ tx РїРѕ txid: S3-P09 raw-Р·Р°РїРёСЃСЊ РІ `transactions` CF
    /// (Stage 4 ADR-0030 escrow-РІР°Р»РёРґР°С†РёСЏ С‡РёС‚Р°РµС‚ РѕС‚СЃСЋРґР°). Р”Р»СЏ tx РёР·
    /// mempool вЂ” [`Self::mempool_tx`].
    pub fn get_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let raw = guard
            .storage
            .engine()
            .get(Cf::Transactions, &tx_raw_key(txid))
            .ok()
            .flatten()?;
        codec::decode_tx(&raw).ok()
    }

    /// S3-P09: O(1) РєСЌС€ `contract_address в†’ storage_root` (point-get РІ
    /// `contract_storage` CF, tagged sub-space). `None` = РЅРµС‚ Р·Р°РїРёСЃРё
    /// (РЅРµ-РєРѕРЅС‚СЂР°РєС‚ РёР»Рё РєРѕРЅС‚СЂР°РєС‚ Р±РµР· storage-Р·Р°РїРёСЃРµР№). РђРІС‚РѕСЂРёС‚РµС‚РЅС‹Р№
    /// РёСЃС‚РѕС‡РЅРёРє вЂ” `AccountState.storage_root`; РєСЌС€ РёРЅРІР°Р»РёРґРёСЂСѓРµС‚СЃСЏ РїСЂРё
    /// РєР°Р¶РґРѕР№ Р·Р°РїРёСЃРё СЃР»РѕС‚РѕРІ (СЃРј. `save_state_engine`).
    pub fn contract_storage_root(&self, address: &str) -> Option<[u8; 32]> {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let raw = guard
            .storage
            .engine()
            .get(Cf::ContractStorage, &contract_storage_root_key(address))
            .ok()
            .flatten()?;
        raw.try_into().ok()
    }

    // ------------------------------------------------------------------ state

    pub fn get_balance(&self, address: &str) -> u64 {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .balance(address)
    }

    /// Confirmed balance adjusted by mempool sends/receipts (BF-S4-P07).
    /// Shared by the MCP and agent API adapters so both report the same
    /// pending figure; u64 addition is commutative, so order cannot change it.
    pub fn pending_balance(&self, address: &str) -> u64 {
        let mut delta = i128::from(self.get_balance(address));
        for tx in self.mempool_transactions() {
            if !tx.is_coinbase() && tx.sender() == address {
                let reserved = tx
                    .value()
                    .saturating_add(tx.max_fee_per_gas().saturating_mul(
                        strangecoin_core::economics::fee_market::tx_gas_limit(&tx),
                    ));
                delta -= i128::from(reserved);
            }
            if tx.receiver() == Some(address) {
                delta += i128::from(tx.value());
            }
        }
        delta.clamp(0, i128::from(u64::MAX)) as u64
    }

    pub fn get_nonce(&self, address: &str) -> u64 {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .nonce(address)
    }

    pub fn get_account(&self, address: &str) -> Option<AccountState> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .get(address)
    }

    pub fn has_account(&self, address: &str) -> bool {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .contains_key(address)
    }

    pub fn first_account(&self) -> Option<String> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .keys()
            .next()
            .cloned()
    }

    pub fn account_keys(&self) -> Vec<String> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .keys()
            .cloned()
            .collect()
    }

    pub fn total_supply(&self) -> u64 {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .total_supply()
    }

    /// S5-core-P07: real validator deposits from the state-root-committed
    /// `stake/` accounts (sorted by validator, no clock/RNG).
    pub fn validator_set(&self) -> Vec<strangecoin_core::Deposit> {
        let inner = self.inner.read().expect(BLOCKCHAIN_LOCK);
        strangecoin_core::economics::staking::validator_set(inner.balances.accounts())
    }

    pub fn validator_deposit(&self, validator: &str) -> u64 {
        let inner = self.inner.read().expect(BLOCKCHAIN_LOCK);
        strangecoin_core::economics::staking::deposit_of(inner.balances.accounts(), validator)
    }

    pub fn nonzero_balances(&self) -> HashMap<String, u64> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .nonzero_balances()
    }

    pub fn state_snapshot(&self) -> StateCache {
        self.inner.read().expect(BLOCKCHAIN_LOCK).balances.clone()
    }

    pub fn ensure_account(&self, address: &str) {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .balances
            .ensure_account(address);
    }

    pub fn with_state_cache_mut<R>(&self, f: impl FnOnce(&mut StateCache) -> R) -> R {
        f(&mut self.inner.write().expect(BLOCKCHAIN_LOCK).balances)
    }

    pub fn rebuild_state_cache(&self) -> Result<(), StrangecoinError> {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .rebuild_state_cache()
    }

    // ---------------------------------------------------------------- mempool

    pub fn mempool_len(&self) -> usize {
        self.inner.read().expect(BLOCKCHAIN_LOCK).mempool.len()
    }

    pub fn mempool_is_empty(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).mempool.is_empty()
    }

    pub fn mempool_contains(&self, txid: &[u8; 32]) -> bool {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .mempool
            .contains(txid)
    }

    /// Рўx РїРѕ txid РёР· mempool (S2-P13 gossip GET_DATA в†’ TX).
    pub fn mempool_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .mempool
            .get(txid)
            .cloned()
    }

    // ------------------------------------------------------ encrypted mempool

    /// S5-core-P04 (ADR-0040): enable the sealed mempool path and install the
    /// trusted key holder (production v1) or a test decryptor.
    pub fn set_encrypted_mode(
        &self,
        enabled: bool,
        decryptor: Option<Arc<dyn crate::mempool::encrypted::Decryptor>>,
    ) {
        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        bc.encrypted_mode = enabled;
        bc.encrypted_decryptor = decryptor;
    }

    pub fn encrypted_mode_enabled(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).encrypted_mode
    }

    /// Install the node-level announce hook for locally submitted sealed
    /// envelopes (S5-core-P04 P2P relay).
    pub fn set_sealed_announcer(&self, announcer: Option<SealedAnnouncer>) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).sealed_announcer = announcer;
    }

    /// Admit a sealed carrier relayed by a peer. Returns `true` only when
    /// newly pooled (drives relay-without-loops); duplicates, replays of
    /// committed carriers/reveals and a disabled mode all return `false`.
    pub fn insert_sealed_from_peer(&self, sealed: strangecoin_core::types::SealedTx) -> bool {
        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        if !bc.encrypted_mode {
            return false;
        }
        let txid = crate::mempool::encrypted::carrier_txid(&sealed);
        if bc.encrypted_pool.envelope(&txid).is_some() || bc.encrypted_pool.has_reveal(&txid) {
            return false;
        }
        if sealed_commitment_in_chain(&bc.chain, &txid) {
            return false;
        }
        let next_height = bc.chain.last().map(|tip| tip.index + 1).unwrap_or(0);
        let base_fee = bc.chain.last().map(|tip| tip.base_fee_per_gas).unwrap_or(0);
        bc.encrypted_pool.set_base_fee(base_fee);
        let fee_active = bc.rules.expected_version(next_height)
            >= strangecoin_core::economics::fee_market::FEE_MARKET_CONSENSUS_VERSION;
        bc.encrypted_pool.set_fee_active(fee_active);
        match bc.encrypted_pool.insert_sealed(sealed) {
            Ok(_) => true,
            Err(err) => {
                tracing::debug!(
                    target = "mempool::encrypted",
                    error = %err,
                    "peer sealed envelope rejected"
                );
                false
            }
        }
    }

    pub fn encrypted_pool_len(&self) -> usize {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .encrypted_pool
            .len()
    }

    // ------------------------------------------- account abstraction (UserOp)

    /// S5-core-P05 (ADR-0041 §5): opt-in bundler/userop path. `false` by
    /// default — configured from `[aa] bundler_enabled` at startup only.
    pub fn set_aa_mode(&self, enabled: bool) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).aa_mode = enabled;
    }

    pub fn aa_mode_enabled(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).aa_mode
    }

    /// Install the bundler's signing key. `None` keeps the bundler idle even
    /// when `[aa] bundler_enabled` is true (honest: no fabricated signature).
    pub fn set_bundler_key(&self, key: Option<secp256k1::SecretKey>) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).bundler_key = key;
    }

    /// DEVNET/TEST seam: seed an on-chain paymaster deposit. The record is the
    /// same `balance:u64 LE || pubkey:33` value the WASM paymaster contract
    /// writes at key `blake3(address)` (ADR-0032 §2).
    pub fn seed_paymaster_deposit(
        &self,
        paymaster: &str,
        agent: &str,
        amount: u64,
        pubkey: [u8; 33],
    ) {
        let key = *blake3::hash(agent.as_bytes()).as_bytes();
        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        let slots = bc
            .balances
            .contract_storage_mut()
            .entry(paymaster.to_string())
            .or_default();
        let mut record = Vec::with_capacity(41);
        record.extend_from_slice(&amount.to_le_bytes());
        record.extend_from_slice(&pubkey);
        slots.insert(key, record);
    }

    /// DEVNET ONLY: set the tip header's base fee for fee-market tests. Never
    /// available on a normal node (`devnet_enabled` is CLI-only, config-gated
    /// out). The next crafted block still recomputes the fee deterministically.
    pub fn dev_set_tip_base_fee(&self, base_fee: u64) -> Result<(), StrangecoinError> {
        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        if !bc.devnet_enabled {
            return Err(StrangecoinError::ConfigError(
                "base fee override is only available on a local devnet".into(),
            ));
        }
        let tip = bc
            .chain
            .last_mut()
            .ok_or_else(|| StrangecoinError::ConfigError("devnet has no tip to adjust".into()))?;
        tip.base_fee_per_gas = base_fee;
        Ok(())
    }

    /// On-chain deposit of `agent` at `paymaster` (ADR-0032 §2). Zero when no
    /// contract record exists — solvency then fails closed at admission.
    pub fn paymaster_deposit(&self, paymaster: &str, agent: &str) -> u64 {
        let key = *blake3::hash(agent.as_bytes()).as_bytes();
        self.state_snapshot()
            .contract_storage()
            .get(paymaster)
            .and_then(|slots| slots.get(&key))
            .and_then(|record| record.get(..8))
            .map(|bytes| {
                let mut value = [0u8; 8];
                value.copy_from_slice(bytes);
                u64::from_le_bytes(value)
            })
            .unwrap_or(0)
    }

    /// Install the read-only paymaster policy snapshot used by the MCP
    /// economy tools (S5-mcp-P01). Config+restart operation; clones share it.
    pub fn set_paymaster_policy(&self, snapshot: PaymasterPolicySnapshot) {
        *self
            .paymaster_policy
            .write()
            .expect("paymaster policy lock poisoned") = Some(snapshot);
    }

    /// Current policy snapshot (shared with every facade clone).
    pub fn paymaster_policy(&self) -> Option<PaymasterPolicySnapshot> {
        self.paymaster_policy
            .read()
            .expect("paymaster policy lock poisoned")
            .clone()
    }

    /// Admit a UserOperation into the separate pool. Fails closed while the
    /// bundler is disabled or SCIP-6 is not active at the next height.
    pub fn submit_user_op(
        &self,
        op: strangecoin_core::UserOperation,
    ) -> Result<[u8; 32], StrangecoinError> {
        use strangecoin_core::aa::ACCOUNT_ABSTRACTION_CONSENSUS_VERSION;
        use strangecoin_core::economics::fee_market::FEE_MARKET_CONSENSUS_VERSION;
        use strangecoin_core::mempool::userop::{user_op_id, UserOpAdmission};
        use strangecoin_core::mempool::MempoolTrait;

        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        let next_height = bc.chain.last().map(|tip| tip.index + 1).unwrap_or(0);
        let id = user_op_id(&op);
        let hash_hex = hex::encode(id);
        let sender = op.sender.clone();
        let nonce = op.nonce;
        let bus = self.event_bus();
        let emit = |state: &str, reason: Option<String>| {
            bus.publish(NodeEvent::UserOpLifecycle {
                hash_hex: hash_hex.clone(),
                state: state.to_string(),
                height: next_height,
                sender: Some(sender.clone()),
                nonce: Some(nonce),
                reason,
            });
        };
        if !bc.aa_mode {
            drop(bc);
            emit("rejected", Some("AaDisabled".into()));
            return Err(StrangecoinError::AaDisabled);
        }
        let version = bc.rules.expected_version(next_height);
        if version < ACCOUNT_ABSTRACTION_CONSENSUS_VERSION {
            drop(bc);
            emit(
                "rejected",
                Some(format!("AaNotActive at height {next_height}")),
            );
            return Err(StrangecoinError::AaNotActive {
                height: next_height,
            });
        }
        let base_fee = bc.chain.last().map(|tip| tip.base_fee_per_gas).unwrap_or(0);
        // ADR-0032: read the deposit from on-chain contract storage. A broken
        // sponsor envelope yields 0, so admission fails closed (#33).
        let deposit = if op.paymaster_and_data.is_empty() {
            0
        } else {
            match strangecoin_core::aa::parse_paymaster_data(&op.paymaster_and_data) {
                Ok(sponsor) => {
                    let key = *blake3::hash(op.sender.as_bytes()).as_bytes();
                    bc.balances
                        .contract_storage()
                        .get(&sponsor.address)
                        .and_then(|slots| slots.get(&key))
                        .and_then(|record| record.get(..8))
                        .map(|bytes| {
                            let mut value = [0u8; 8];
                            value.copy_from_slice(bytes);
                            u64::from_le_bytes(value)
                        })
                        .unwrap_or(0)
                }
                Err(_) => 0,
            }
        };
        let ctx = UserOpAdmission {
            base_fee,
            fee_active: version >= FEE_MARKET_CONSENSUS_VERSION,
            deposit,
            active: true,
        };
        let outcome = match bc.userop_mempool.insert(op, &ctx) {
            Ok(outcome) => outcome,
            Err(err) => {
                let reason = err.to_string();
                drop(bc);
                emit("rejected", Some(reason.clone()));
                return Err(StrangecoinError::InvalidUserOp(reason));
            }
        };
        drop(bc);
        // S5-mcp-P02: real submission lifecycle — `submitted` then `pooled`
        // in a fixed order (deterministic for identical inputs).
        emit("submitted", None);
        emit("pooled", None);
        if let crate::mempool::userop::UserOpInsertOutcome::Replaced(mut evicted) = outcome {
            evicted.sort_unstable();
            for old in evicted {
                bus.publish(NodeEvent::UserOpLifecycle {
                    hash_hex: hex::encode(old),
                    state: "rejected".into(),
                    height: next_height,
                    sender: None,
                    nonce: None,
                    reason: Some(REASON_REPLACED.into()),
                });
            }
        }
        Ok(id)
    }

    pub fn user_op_by_hash(&self, id: &[u8; 32]) -> Option<strangecoin_core::UserOperation> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .userop_mempool
            .op(id)
            .cloned()
    }

    pub fn user_op_pool_entries(&self, max_count: usize) -> Vec<strangecoin_core::UserOperation> {
        use strangecoin_core::mempool::MempoolTrait;
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .userop_mempool
            .get_pending(max_count)
    }

    pub fn user_op_pool_len(&self) -> usize {
        use strangecoin_core::mempool::MempoolTrait;
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .userop_mempool
            .len()
    }

    /// Honest tip-only receipt lookup: a UserOp receipt is the EntryPoint
    /// frame whose return data commits to its hash. No receipts CF exists
    /// (ADR-0024), so older receipts are reported as absent.
    pub fn user_op_receipt(&self, id: &[u8; 32]) -> Option<strangecoin_core::Receipt> {
        let bc = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let tip = bc.chain.last()?;
        let matching = tip.transactions.iter().find(|tx| match tx {
            Transaction::Call(call) if call.to == "0x08" => {
                strangecoin_core::aa::decode_bundle(&call.data)
                    .map(|ops| ops.iter().any(|op| op.hash() == *id))
                    .unwrap_or(false)
            }
            _ => false,
        })?;
        let txid = strangecoin_core::serialize::txid(matching);
        bc.receipts
            .iter()
            .find(|receipt| receipt.txid == txid)
            .cloned()
    }

    /// S5-core-P04: carriers + released reveals ready for a crafted block at
    /// `height` (devnet instant mining path).
    pub fn encrypted_block_transactions(&self, height: u64) -> Vec<Transaction> {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .plan_encrypted_transactions(height, 1000)
    }

    /// Admit a sealed carrier (pre-decryption validation: caps, ciphertext
    /// dedup, fee floor, chain id). Fail-closed while the mode is disabled.
    pub fn submit_sealed_transaction(
        &self,
        sealed: strangecoin_core::types::SealedTx,
    ) -> Result<[u8; 32], StrangecoinError> {
        let mut bc = self.inner.write().expect(BLOCKCHAIN_LOCK);
        if !bc.encrypted_mode {
            return Err(StrangecoinError::EncryptedMempoolDisabled);
        }
        let next_height = bc.chain.last().map(|tip| tip.index + 1).unwrap_or(0);
        let base_fee = bc.chain.last().map(|tip| tip.base_fee_per_gas).unwrap_or(0);
        bc.encrypted_pool.set_base_fee(base_fee);
        let fee_active = bc.rules.expected_version(next_height)
            >= strangecoin_core::economics::fee_market::FEE_MARKET_CONSENSUS_VERSION;
        bc.encrypted_pool.set_fee_active(fee_active);
        let commitment = crate::mempool::encrypted::carrier_txid(&sealed);
        if sealed_commitment_in_chain(&bc.chain, &commitment) {
            return Err(StrangecoinError::SealedRejected(
                "duplicate sealed transaction (ciphertext commitment already committed)".into(),
            ));
        }
        #[cfg(feature = "net")]
        let frame = crate::network::protocol::encrypted::encode_sealed_tx(&sealed).ok();
        #[cfg(not(feature = "net"))]
        let frame: Option<Vec<u8>> = None;
        let txid = bc
            .encrypted_pool
            .insert_sealed(sealed)
            .map_err(|err| StrangecoinError::SealedRejected(err.to_string()))?;
        let announcer = bc.sealed_announcer.clone();
        drop(bc);
        if let (Some(announcer), Some(frame)) = (announcer, frame) {
            announcer(&frame);
        }
        Ok(txid)
    }

    /// Pending sealed envelope by ciphertext commitment (P2P relay).
    pub fn sealed_envelope(&self, txid: &[u8; 32]) -> Option<strangecoin_core::types::SealedTx> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .encrypted_pool
            .envelope(txid)
            .cloned()
    }

    /// Chain/pool-derived lifecycle status of a sealed transaction
    /// (`sc_getSealedTransaction`).
    pub fn sealed_status(
        &self,
        sealed_txid: &[u8; 32],
    ) -> Option<crate::mempool::encrypted::SealedLifecycle> {
        use crate::mempool::encrypted::SealedLifecycle;
        let bc = self.inner.read().expect(BLOCKCHAIN_LOCK);
        if let Some(reveal) = bc.encrypted_pool.reveal(sealed_txid) {
            return Some(SealedLifecycle {
                state: "reveal_queued".into(),
                sealed_height: Some(reveal.sealed_height),
                reveal_height: None,
                gas_used: None,
            });
        }
        if bc.encrypted_pool.envelope(sealed_txid).is_some() {
            return Some(SealedLifecycle {
                state: "pending_pool".into(),
                sealed_height: None,
                reveal_height: None,
                gas_used: None,
            });
        }
        let tip_height = bc.chain.last().map(|b| b.index);
        let mut sealed_height = None;
        for block in &bc.chain {
            for tx in &block.transactions {
                if tx.is_sealed() && strangecoin_core::serialize::txid(tx) == *sealed_txid {
                    sealed_height = Some(block.index);
                }
            }
        }
        let sealed_height = sealed_height?;
        for block in &bc.chain {
            for tx in &block.transactions {
                if let Transaction::Reveal(reveal) = tx {
                    if reveal.sealed_txid != *sealed_txid {
                        continue;
                    }
                    let receipt = if tip_height == Some(block.index) {
                        bc.receipts.iter().find(|r| r.txid == *sealed_txid).cloned()
                    } else {
                        None
                    };
                    let state = match receipt.as_ref().map(|r| r.status) {
                        Some(strangecoin_core::vm::TxStatus::SealedInvalid) => "sealed_invalid",
                        _ => "revealed",
                    };
                    return Some(SealedLifecycle {
                        state: state.into(),
                        sealed_height: Some(sealed_height),
                        reveal_height: Some(block.index),
                        gas_used: receipt.map(|r| r.gas_used),
                    });
                }
            }
        }
        Some(SealedLifecycle {
            state: "sealed_pending".into(),
            sealed_height: Some(sealed_height),
            reveal_height: None,
            gas_used: None,
        })
    }

    /// РљР°РЅРѕРЅРёС‡РµСЃРєРёР№ Р±Р»РѕРє РїРѕ hex-С…РµС€Сѓ (S2-P13 gossip GET_DATA в†’ BLOCK).
    ///
    /// S3-P09: O(1) вЂ” `hash в†’ height` РёРЅРґРµРєСЃ, Р·Р°С‚РµРј point-get Р±Р»РѕРєР°;
    /// РїСЂРµР¶РЅРёР№ scan РїРѕ `chain` СѓРґР°Р»С‘РЅ. Stale/Р±РёС‚С‹Р№ РёРЅРґРµРєСЃ (РїСЂРѕС‡РёС‚Р°РЅРЅС‹Р№
    /// Р±Р»РѕРє РЅРµ СЃРѕРІРїР°РґР°РµС‚ С…РµС€РµРј) в†’ `None`, РєР°Рє Рё РЅРµРІР°Р»РёРґРЅС‹Р№ hex.
    pub fn block_by_hash(&self, block_hash: &str) -> Option<Block> {
        let hash: [u8; 32] = hex::decode(block_hash).ok()?.try_into().ok()?;
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let engine = guard.storage.engine();
        let height_bytes = engine
            .get(Cf::Blocks, &block_hash_index_key(&hash))
            .ok()
            .flatten()?;
        let height = codec::decode_u64(&height_bytes).ok()?;
        let block_bytes = engine
            .get(Cf::Blocks, &block_by_height_key(height))
            .ok()
            .flatten()?;
        let block = codec::decode_block(&block_bytes).ok()?;
        (block.hash == block_hash).then_some(block)
    }

    /// S3-P09: O(1) РїСЂРёСЃСѓС‚СЃС‚РІРёРµ Р±Р»РѕРєР° РІ РєР°РЅРѕРЅРёС‡РµСЃРєРѕР№ С†РµРїРѕС‡РєРµ вЂ” РїРѕ
    /// `hash в†’ height` РёРЅРґРµРєСЃСѓ (Р±РµР· С‡С‚РµРЅРёСЏ С‚РµР»Р° Р±Р»РѕРєР°); scan СѓРґР°Р»С‘РЅ.
    pub fn chain_contains_block(&self, block_hash: &str) -> bool {
        let Some(hash): Option<[u8; 32]> = hex::decode(block_hash)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
        else {
            return false;
        };
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        guard
            .storage
            .engine()
            .get(Cf::Blocks, &block_hash_index_key(&hash))
            .ok()
            .flatten()
            .is_some()
    }

    // ------------------------------------------------------------- stateless

    /// State witness РґР»СЏ Р±Р»РѕРєР° РЅР° `height` (S3-P11, BF-S3-P04).
    ///
    /// Pre-state СЂРµРєРѕРЅСЃС‚СЂСѓРёСЂСѓРµС‚СЃСЏ РєР°СЃРєР°РґРѕРј: `state_history`-РѕС‚РєР°С‚ РґР»СЏ СЃРІРµР¶РµРіРѕ
    /// Р±Р»РѕРєР° (РѕРґРёРЅ height) Рё РґР»СЏ Р±Р»РѕРєР° РІРЅСѓС‚СЂРё retention-РѕРєРЅР°, РїРѕР»РЅС‹Р№ replay
    /// `chain[..height]` вЂ” fallback РґР»СЏ РіР»СѓР±РѕРєРѕР№ РёСЃС‚РѕСЂРёРё Рё РїСЂРё СЂР°СЃС…РѕР¶РґРµРЅРёРё
    /// РІРѕСЃСЃС‚Р°РЅРѕРІР»РµРЅРЅРѕРіРѕ root СЃ root'РѕРј СЂРѕРґРёС‚РµР»СЏ. Р“СЂР°РЅРёС†Р° РѕРєРЅР° СЃС‚СЂРѕРіР°СЏ:
    /// `height > tip в€’ retention_blocks` (СЃС‚СЂРѕРєРё РЅР° cutoff СѓР¶Рµ СѓРґР°Р»РµРЅС‹
    /// sweep'РѕРј S3-P12); РІ archival-СЂРµР¶РёРјРµ РѕРєРЅРѕ РЅРµРѕРіСЂР°РЅРёС‡РµРЅРѕ `chain_base`.
    ///
    /// Р РµРєРѕРЅСЃС‚СЂСѓРєС†РёСЏ Рё replay РёРґСѓС‚ РІРЅРµ blockchain-Р»РѕРєР° (СЃРЅРёРјРєРё РєР»РѕРЅРёСЂСѓСЋС‚СЃСЏ
    /// РїРѕРґ read-lock), С‡С‚РѕР±С‹ РЅРµ Р±Р»РѕРєРёСЂРѕРІР°С‚СЊ writers.
    pub fn build_witness_for_block(
        &self,
        height: u64,
    ) -> Result<strangecoin_core::StateWitness, StrangecoinError> {
        self.build_witness_for_block_with_mode(height, WitnessBuildMode::Auto)
            .map(|(witness, _)| witness)
    }

    /// [`Self::build_witness_for_block`] with an explicit reconstruction path
    /// and deterministic work counters. `#[doc(hidden)]`: intended for the
    /// equivalence/micro-assert tests, not for consensus or wire callers.
    #[doc(hidden)]
    pub fn build_witness_for_block_with_mode(
        &self,
        height: u64,
        mode: WitnessBuildMode,
    ) -> Result<(strangecoin_core::StateWitness, WitnessBuildStats), StrangecoinError> {
        let (pre_state, block, _chain_id, stats) = self.witness_pre_state(height, mode, false)?;
        Ok((strangecoin_core::build_witness(&pre_state, &block)?, stats))
    }

    /// Reconstruct the pre-state of `height` once for both witness codecs.
    /// `force_replay` is set by v2: `state_history` restores account rows only,
    /// not contract storage, so a contract block must replay from genesis to
    /// obtain a sound storage pre-image (documented FBP in Amendment E).
    fn witness_pre_state(
        &self,
        height: u64,
        mode: WitnessBuildMode,
        force_replay: bool,
    ) -> Result<(strangecoin_core::State, Block, u32, WitnessBuildStats), StrangecoinError> {
        let (
            chain,
            target_pos,
            current,
            pruning,
            engine,
            allow_grant_blocks,
            allow_zero_state_root,
            rules,
            chain_id,
        ) = {
            let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
            // S3-P13: map real height в†’ vector position (snapshot chains
            // start at `chain[0].index > 0`).
            let chain_base = guard.chain.first().map(|b| b.index).unwrap_or(0);
            let Some(idx) = height
                .checked_sub(chain_base)
                .filter(|&i| i < guard.chain.len() as u64)
            else {
                return Err(StrangecoinError::InvalidBlock(format!(
                    "witness height {} out of range (chain base {}, len {})",
                    height,
                    chain_base,
                    guard.chain.len()
                )));
            };
            (
                guard.chain.clone(),
                idx as usize,
                guard.balances.clone(),
                guard.pruning,
                Arc::clone(guard.storage.engine()),
                guard.allow_grant_blocks,
                guard.allow_zero_state_root,
                guard.rules.clone(),
                guard.chain_id,
            )
        };

        let mode = match mode {
            WitnessBuildMode::Auto if !force_replay => {
                let tip = chain.last().map(|block| block.index).unwrap_or(height);
                if pruning.archival || height > tip.saturating_sub(pruning.retention_blocks) {
                    WitnessBuildMode::Windowed
                } else {
                    WitnessBuildMode::Replay
                }
            }
            WitnessBuildMode::Auto => WitnessBuildMode::Replay,
            explicit => explicit,
        };

        // Genesis has no parent commitment against which to validate an
        // unwind, so it always takes the replay path.
        let candidate = if target_pos > 0 && !matches!(mode, WitnessBuildMode::Replay) {
            let positions: Vec<usize> = if matches!(mode, WitnessBuildMode::Fresh) {
                vec![chain.len() - 1]
            } else {
                (target_pos..chain.len()).rev().collect()
            };
            StateCache::reconstruct_pre_state_via_history(
                engine.as_ref(),
                &chain,
                positions.into_iter(),
                &current,
            )
            .ok()
            .filter(|(pre, _, _)| {
                compute_state_root(pre.accounts()) == chain[target_pos - 1].state_root
            })
            .map(|(pre, heights, rows)| {
                (
                    pre.to_state(),
                    WitnessBuildStats {
                        history_heights: heights,
                        history_rows: rows,
                        ..WitnessBuildStats::default()
                    },
                )
            })
        } else {
            None
        };

        let (pre_state, stats) = match candidate {
            Some(reconstructed) => reconstructed,
            None => {
                let (pre_cache, _receipts) = StateCache::rebuild_from_chain(
                    &chain[..target_pos],
                    block_executor::now_secs(),
                    allow_grant_blocks,
                    allow_zero_state_root,
                    &rules,
                    chain_id,
                )?;
                (
                    pre_cache.to_state(),
                    WitnessBuildStats {
                        replayed_blocks: target_pos,
                        ..WitnessBuildStats::default()
                    },
                )
            }
        };
        Ok((pre_state, chain[target_pos].clone(), chain_id, stats))
    }

    /// Version-2 witness for the stateless-VM light path (S4-res-P03). The
    /// code preimages come from the node's code registry; replay is forced so
    /// the storage-sibling proofs describe the real pre-state of that height.
    pub fn build_witness_v2_for_block(
        &self,
        height: u64,
    ) -> Result<strangecoin_core::StateWitnessV2, StrangecoinError> {
        let (pre_state, block, chain_id, _stats) =
            self.witness_pre_state(height, WitnessBuildMode::Auto, true)?;
        let codes = self.inner.read().expect(BLOCKCHAIN_LOCK).codes.clone();
        Ok(strangecoin_core::build_witness_v2(
            &pre_state, &block, chain_id, &codes,
        )?)
    }

    /// РџСЂРѕРІРµСЂРєР° РІС…РѕРґСЏС‰РµРіРѕ Р±Р»РѕРєР° СЃ stateless-СЃРІРёРґРµС‚РµР»РµРј РїСЂРѕС‚РёРІ parent'Р°
    /// СЌС‚РѕР№ С†РµРїРѕС‡РєРё (S3-P11): parent РёС‰РµС‚СЃСЏ РїРѕ `block.previous_hash`
    /// (in-memory `chain`), РµРіРѕ `state_root` вЂ” pre-state root РґР»СЏ
    /// [`verify_block_stateless`](strangecoin_core::verify_block_stateless).
    ///
    /// РќР°Р·РЅР°С‡РµРЅРёРµ вЂ” Р±СѓРґСѓС‰РёРµ stateless relay-РїСѓС‚Рё; **wire-РёРЅС‚РµРіСЂР°С†РёСЏ
    /// (strangecoin-net message enum) вЂ” Stage 4+ residual**, Р·РґРµСЃСЊ С‚РѕР»СЊРєРѕ
    /// API + С‚РµСЃС‚С‹. Genesis (`index == 0`) РЅРµ РїРѕРґРґРµСЂР¶РёРІР°РµС‚СЃСЏ: incoming
    /// genesis РЅРµ РёРјРµРµС‚ parent'Р° РІ С†РµРїРѕС‡РєРµ в†’ `InvalidBlock`.
    ///
    /// BF-S3-P03 (variant B, v1 only): Р±Р»РѕРєРё СЃ Create/Call С‚СЂР°РЅР·Р°РєС†РёСЏРјРё
    /// stateless РЅРµ РІРµСЂРёС„РёС†РёСЂСѓСЋС‚СЃСЏ вЂ” core РІРѕР·РІСЂР°С‰Р°РµС‚ С‚РёРїРёР·РёСЂРѕРІР°РЅРЅСѓСЋ РѕС€РёР±РєСѓ
    /// `CoreError::ContractBlockUnsupported` (РјР°РїРїРёС‚СЃСЏ РІ `InvalidBlock` СЃ
    /// РїРѕРґСЃРєР°Р·РєРѕР№ В«full-node replayВ»), РµС‰С‘ РґРѕ РїСЂРѕРІРµСЂРєРё witness. Р”Р»СЏ v2
    /// РёСЃРїРѕР»СЊР·СѓР№С‚Рµ [`Self::verify_incoming_block_with_witness_v2`].
    pub fn verify_incoming_block_with_witness(
        &self,
        block: &Block,
        witness: &strangecoin_core::StateWitness,
    ) -> Result<(), StrangecoinError> {
        let (parent_root, chain_id) = self.stateless_parent(block)?;
        strangecoin_core::verify_block_stateless(&parent_root, block, chain_id, witness)?;
        Ok(())
    }

    fn stateless_parent(&self, block: &Block) -> Result<([u8; 32], u32), StrangecoinError> {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        let parent = guard
            .chain
            .iter()
            .find(|candidate| candidate.hash == block.previous_hash)
            .ok_or_else(|| {
                StrangecoinError::InvalidBlock(
                    "parent block not found for stateless verification".to_string(),
                )
            })?;
        if parent.index + 1 != block.index {
            return Err(StrangecoinError::InvalidBlock(format!(
                "block index {} does not follow parent index {}",
                block.index, parent.index
            )));
        }
        Ok((parent.state_root, guard.chain_id))
    }

    /// S4-res-P03 variant A: stateless verification of contract blocks from a
    /// v2 witness. The VM runtime is injected through the core trait вЂ” a
    /// caller without a VM cannot silently accept a contract block.
    pub fn verify_incoming_block_with_witness_v2<V: strangecoin_core::VmExecutor>(
        &self,
        block: &Block,
        witness: &strangecoin_core::StateWitnessV2,
        vm: &mut V,
    ) -> Result<(), StrangecoinError> {
        let (parent_root, chain_id) = self.stateless_parent(block)?;
        strangecoin_core::verify_block_stateless_with_vm(
            &parent_root,
            block,
            chain_id,
            witness,
            vm,
        )?;
        Ok(())
    }

    pub fn mempool_transactions(&self) -> Vec<Transaction> {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .mempool
            .transactions()
    }

    pub fn apply_tx(&self, transaction: Transaction) -> Result<(), StrangecoinError> {
        let outcome = self
            .inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .add_transaction(transaction)?;
        if let crate::mempool::InsertOutcome::Replaced(evicted) = outcome {
            for evicted_id in evicted {
                self.event_bus
                    .publish(crate::events::NodeEvent::TxRejected {
                        txid: hex::encode(evicted_id),
                        reason: crate::events::REASON_REPLACED.to_string(),
                    });
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------- flags

    pub fn allow_grant_blocks(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).allow_grant_blocks
    }

    pub fn set_allow_grant_blocks(&self, allow: bool) {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .allow_grant_blocks = allow;
    }

    /// SCIP-0002 / BUG-S1-002: legacy regtest opt-in for zero `state_root`
    /// blocks. Never enabled on mainnet/testnet (`Config::validate`).
    pub fn set_allow_zero_state_root(&self, allow: bool) {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .allow_zero_state_root = allow;
    }

    /// Effective pruning config (S3-P12, ADR-0025) вЂ” mostly for tests
    /// and diagnostics; production writes it once via
    /// [`Self::set_pruning`].
    pub fn pruning(&self) -> crate::storage::PruningConfig {
        self.inner.read().expect(BLOCKCHAIN_LOCK).pruning
    }

    /// Apply the `[pruning]` + `[node] mode` resolution
    /// (`Config::pruning_config()`, S3-P12). Mirrors
    /// [`Self::set_allow_grant_blocks`]: main wires config flags after
    /// construction, before the node starts serving.
    pub fn set_pruning(&self, cfg: crate::storage::PruningConfig) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).pruning = cfg;
    }

    /// S4-core-P04: whether this facade is serving a local devnet. Set only
    /// by `strangecoin devnet start`; fail-closed everywhere else.
    pub fn devnet_enabled(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).devnet_enabled
    }

    /// S4-core-P04: opt in to the devnet-only instant-mining seam. Refuses
    /// any chain other than regtest (the DEV mnemonic is isolated to
    /// `chain_id == 3` by the S4-core-P04 KР“).
    pub fn set_devnet_enabled(&self, enabled: bool) -> Result<(), StrangecoinError> {
        let mut guard = self.inner.write().expect(BLOCKCHAIN_LOCK);
        if enabled && guard.chain_id != crate::consensus::CHAIN_ID_REGTEST {
            return Err(StrangecoinError::ConfigError(
                "devnet mode is regtest-only (chain_id 3); refusing to enable".into(),
            ));
        }
        guard.devnet_enabled = enabled;
        Ok(())
    }

    // -------------------------------------------------------------- operations

    pub fn mine_block(
        &self,
        progress_tx: mpsc::Sender<String>,
        shutdown: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Option<Block> {
        let block = self
            .inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .mine_block(progress_tx, shutdown);
        if let Some(block) = &block {
            self.publish_tail_activation_if_due(block.index);
        }
        block
    }

    pub fn validate_chain(&self) -> bool {
        self.inner.read().expect(BLOCKCHAIN_LOCK).validate_chain()
    }

    pub fn save_state(&self) {
        self.inner.write().expect(BLOCKCHAIN_LOCK).save_state();
    }

    pub fn grant_initial_balance_to_first_wallet(
        &self,
        wallet_address: &str,
    ) -> Result<bool, StrangecoinError> {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .grant_initial_balance_to_first_wallet(wallet_address)
    }

    /// S4-core-P04: split the regtest genesis balance across the deterministic
    /// DEV accounts in one synthetic grant block (height 1) with an injected
    /// timestamp. No wall clock, no signatures, no consensus rule change вЂ”
    /// the existing `allow_grant_blocks` height-1 escape hatch is reused.
    pub fn devnet_prefund(
        &self,
        addresses: &[String],
        amount: u64,
        timestamp: u64,
    ) -> Result<(), StrangecoinError> {
        self.inner
            .write()
            .expect(BLOCKCHAIN_LOCK)
            .create_devnet_prefund_block(addresses, amount, timestamp)
    }

    pub fn calculate_hash(&self, block: &Block) -> String {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .calculate_hash(block)
    }

    pub fn rules(&self) -> ConsensusManager {
        self.inner.read().expect(BLOCKCHAIN_LOCK).rules.clone()
    }

    /// S5-core-P01: snapshot of the SCIP activation registry for RPC/CLI.
    pub fn scip_registry(&self) -> strangecoin_core::governance::ActivationRegistry {
        self.inner
            .read()
            .expect(BLOCKCHAIN_LOCK)
            .rules
            .registry()
            .clone()
    }

    /// Devnet-only direct activation override (regtest gate enforced here,
    /// never delegated to config or RPC). Returns `false` on any non-regtest
    /// chain вЂ” the caller reports a typed error, no record is written.
    pub fn force_scip_activation(
        &self,
        scip_id: strangecoin_core::governance::ScipId,
        activation_height: u64,
    ) -> Result<(), String> {
        let mut guard = self.inner.write().expect(BLOCKCHAIN_LOCK);
        if !strangecoin_core::consensus::is_regtest(guard.chain_id) || !guard.devnet_enabled {
            return Err("SCIP override is only available in a regtest devnet".into());
        }
        let version = crate::governance::STAGE5_SCIP_VERSIONS
            .iter()
            .find(|(id, _)| *id == scip_id)
            .map(|(_, v)| *v)
            .ok_or_else(|| format!("SCIP-{scip_id} is not tracked by this build"))?;
        guard
            .rules
            .force_activation(strangecoin_core::governance::ActivationRecord {
                scip_id,
                consensus_version: version,
                activation_height,
            })
            .map_err(|e| e.to_string())?;
        guard.save_state();
        Ok(())
    }

    // ------------------------------------------------------------------- wire

    pub fn snapshot_wire(&self) -> ChainSnapshot {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        ChainSnapshot {
            chain: guard.chain.clone(),
            balances: guard.balances.accounts().clone(),
            difficulty: guard.difficulty,
            mempool_txs: Vec::new(),
            total_work: guard.total_work,
        }
    }

    pub fn to_wire_json(&self) -> String {
        serde_json::to_string(&*self.inner.read().expect(BLOCKCHAIN_LOCK)).unwrap()
    }

    pub fn headers_from_height(&self, from_height: u64, max: usize) -> Vec<BlockHeader> {
        super::chain_selector::headers_from_height(
            &self.inner.read().expect(BLOCKCHAIN_LOCK).chain,
            from_height,
            max,
        )
    }

    pub fn blocks_by_hashes(&self, hashes: &[[u8; 32]], max: usize) -> Vec<Block> {
        super::chain_selector::blocks_by_hashes(
            &self.inner.read().expect(BLOCKCHAIN_LOCK).chain,
            hashes,
            max,
        )
    }

    pub fn adopt_wire(&self, snapshot: ChainSnapshot) -> Result<bool, StrangecoinError> {
        self.adopt_candidate(
            snapshot.chain,
            Some(snapshot.balances),
            snapshot.mempool_txs,
            snapshot.difficulty,
        )
    }

    // -------------------------------------------------------------- adoption

    /// Fork-choice adoption via `chain_selector::try_adopt_candidate`.
    pub fn adopt_candidate(
        &self,
        candidate_chain: Vec<Block>,
        candidate_balances: Option<HashMap<String, AccountState>>,
        candidate_mempool_txs: Vec<Transaction>,
        candidate_difficulty: u32,
    ) -> Result<bool, StrangecoinError> {
        let mut guard = self.inner.write().expect(BLOCKCHAIN_LOCK);
        let adopted = super::chain_selector::try_adopt_candidate(
            &mut guard,
            candidate_chain,
            candidate_balances,
            candidate_mempool_txs,
            candidate_difficulty,
        )?;
        drop(guard);
        if adopted {
            self.save_state();
        }
        Ok(adopted)
    }

    // -------------------------------------------------------- escape hatches

    pub fn with_inner<R>(&self, f: impl FnOnce(&Blockchain) -> R) -> R {
        let guard = self.inner.read().expect(BLOCKCHAIN_LOCK);
        f(&guard)
    }

    pub fn with_inner_mut<R>(&self, f: impl FnOnce(&mut Blockchain) -> R) -> R {
        let mut guard = self.inner.write().expect(BLOCKCHAIN_LOCK);
        let before = guard.chain.last().map(|block| block.index);
        let result = f(&mut guard);
        let after = guard.chain.last().map(|block| block.index);
        drop(guard);
        if after > before {
            if let Some(height) = after {
                self.publish_tail_activation_if_due(height);
            }
        }
        result
    }
}

const BLOCKCHAIN_LOCK: &str = "blockchain lock poisoned";

// ------------------------------------------- network view (S2-P06)
//
// Cycle break (ARCHITECT3 В§17): `strangecoin-net` must not depend on the
// monolith, so the SyncEngine talks to `strangecoin_net::BlockchainView`
// instead of this concrete facade
// (crates/strangecoin-net/src/blockchain_view.rs). Inherent methods win
// over trait methods in resolution, so `self.foo()` below delegates to the
// inherent impl of the same name.

#[cfg(feature = "net")]
impl strangecoin_net::BlockchainView for BlockchainFacade {
    fn tip_hash(&self) -> String {
        self.tip_hash()
    }

    fn chain_len(&self) -> usize {
        self.chain_len()
    }

    fn adopt_candidate(
        &self,
        candidate_chain: Vec<Block>,
        candidate_balances: Option<HashMap<String, AccountState>>,
        candidate_mempool_txs: Vec<Transaction>,
        candidate_difficulty: u32,
    ) -> Result<bool, String> {
        self.adopt_candidate(
            candidate_chain,
            candidate_balances,
            candidate_mempool_txs,
            candidate_difficulty,
        )
        .map_err(|e| e.to_string())
    }

    fn apply_tx(&self, transaction: Transaction) -> Result<(), String> {
        self.apply_tx(transaction).map_err(|e| e.to_string())
    }

    fn add_block(&self, block: Block) -> Result<(), String> {
        self.add_block(block).map_err(|e| e.to_string())
    }

    fn chain_contains_tx(&self, tx: &Transaction) -> bool {
        self.chain_contains_tx(tx)
    }

    fn mempool_contains(&self, txid: &[u8; 32]) -> bool {
        self.mempool_contains(txid)
    }

    fn mempool_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        self.mempool_tx(txid)
    }

    fn mempool_txs(&self) -> Vec<Transaction> {
        self.mempool_transactions()
    }

    fn block_by_hash(&self, block_hash: &str) -> Option<Block> {
        self.block_by_hash(block_hash)
    }

    fn save_state(&self) {
        self.save_state();
    }

    fn chain_contains_block(&self, block_hash: &str) -> bool {
        self.chain_contains_block(block_hash)
    }

    fn snapshot_wire(&self) -> ChainSnapshot {
        self.snapshot_wire()
    }

    fn headers_from_height(&self, from_height: u64, max: usize) -> Vec<BlockHeader> {
        self.headers_from_height(from_height, max)
    }

    fn blocks_by_hashes(&self, hashes: &[[u8; 32]], max: usize) -> Vec<Block> {
        self.blocks_by_hashes(hashes, max)
    }

    /// AI-P03 / invariant #24: O(1) `transactions` CF point-get for ACP
    /// escrow verification (delegates to the S3-P09 inherent `get_tx`;
    /// inherent resolution wins over the trait method вЂ” the pattern above).
    fn get_tx(&self, txid: &[u8; 32]) -> Option<Transaction> {
        BlockchainFacade::get_tx(self, txid)
    }

    fn insert_sealed_tx(&self, sealed: strangecoin_core::types::SealedTx) -> bool {
        self.insert_sealed_from_peer(sealed)
    }

    fn sealed_tx(&self, txid: &[u8; 32]) -> Option<strangecoin_core::types::SealedTx> {
        BlockchainFacade::sealed_envelope(self, txid)
    }
}
