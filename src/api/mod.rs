//! Stage-4 wallet API edge (UI-P03, ADR-0031 Amendment C).
//!
//! `src/api/` was a deliberately empty Stage-0 placeholder (BUG-S0-020).
//! UI-P03 fills it with the in-process adapter behind `strangecoin_ui::WalletBackend`.
//! The names mirror `eth_*` JSON-RPC methods so an HTTP client can replace this
//! adapter later without touching the screen layer; no HTTP server or new
//! dependency is introduced here.

#![cfg(feature = "ui")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use strangecoin_core::address::decode_address;
use strangecoin_core::economics::fee_market::{
    decompose_fee, effective_gas_price, tx_gas_limit, FEE_MARKET_CONSENSUS_VERSION,
};
use strangecoin_core::serialize::{deserialize_block, txid};
use strangecoin_core::types::Transaction;
use strangecoin_core::vm::gas::BLOCK_GAS_LIMIT;
use strangecoin_ui::{
    AbiMethod, ContractRecord, FeeBreakdown, FeeQuote, TxHash, TxRecord, TxStatus, WalletBackend,
    WalletError, FEE_HISTORY_BLOCKS,
};

use crate::storage::{block_by_height_key, Cf};
use crate::BlockchainFacade;
use strangecoin_wallet::Wallet;

/// Mutable wallet identity shared with the strangler launcher.
#[derive(Debug, Default)]
pub struct WalletSession {
    pub address: String,
    pub password: String,
}

/// Optional mining dispatch performed after a signed tx is admitted.
pub type SubmitHook = Arc<dyn Fn(&Transaction) + Send + Sync>;

/// In-process implementation of the wallet data-source seam.
pub struct InProcessWalletBackend {
    blockchain: Arc<BlockchainFacade>,
    network_id: u32,
    data_dir: PathBuf,
    session: Arc<Mutex<WalletSession>>,
    submit_hook: Option<SubmitHook>,
}

impl InProcessWalletBackend {
    pub fn new(blockchain: Arc<BlockchainFacade>, network_id: u32, data_dir: PathBuf) -> Self {
        Self {
            blockchain,
            network_id,
            data_dir,
            session: Arc::new(Mutex::new(WalletSession::default())),
            submit_hook: None,
        }
    }

    pub fn session(&self) -> Arc<Mutex<WalletSession>> {
        Arc::clone(&self.session)
    }

    pub fn with_submit_hook(mut self, hook: SubmitHook) -> Self {
        self.submit_hook = Some(hook);
        self
    }

    fn session_address(&self) -> String {
        self.session
            .lock()
            .map(|s| s.address.clone())
            .unwrap_or_default()
    }

    fn session_password(&self) -> Result<String, WalletError> {
        self.session
            .lock()
            .map(|s| s.password.clone())
            .map_err(|_| WalletError::Backend("wallet session lock poisoned".into()))
    }

    fn record(&self, tx: &Transaction, height: Option<u64>, timestamp: u64) -> TxRecord {
        let status = match height {
            Some(_) => TxStatus::Success,
            None => TxStatus::Pending,
        };
        TxRecord {
            txid: format!("0x{}", hex::encode(txid(tx))),
            kind: match tx {
                Transaction::Transfer(_) => "transfer".to_string(),
                Transaction::Create(_) => "create".to_string(),
                Transaction::Call(_) => "call".to_string(),
                Transaction::Sealed(_) => "sealed".to_string(),
                Transaction::Reveal(_) => "reveal".to_string(),
                Transaction::ValidatorDeposit(_) => "validator_deposit".to_string(),
            },
            from: tx.sender().to_string(),
            to: tx.receiver().map(str::to_string),
            amount: tx.value(),
            fee: tx.fee(),
            status,
            height,
            timestamp,
        }
    }

    fn sign_and_admit(&self, mut tx: Transaction) -> Result<TxHash, WalletError> {
        let address = self.session_address();
        let password = self.session_password()?;
        // Keystore filenames are derived from the base64 public key, not the
        // bech32 address (strangecoin_wallet::legacy). Resolve by the loaded
        // key's address instead of guessing a filename — also tolerates older
        // keystores.
        let keystores = Wallet::list_keystores(&self.data_dir)
            .map_err(|err| WalletError::Backend(format!("keystore scan failed: {err}")))?;
        let wallet = keystores
            .iter()
            .find_map(|path| {
                let loaded = Wallet::load(&password, path).ok()?;
                let encoded =
                    strangecoin_core::address::encode_address(&loaded.public_key, self.network_id)
                        .ok()?;
                (encoded == address).then_some(loaded)
            })
            .ok_or_else(|| WalletError::Backend(format!("no keystore for `{address}`")))?;
        wallet
            .sign_transaction(&mut tx)
            .map_err(|err| WalletError::Backend(format!("signing failed: {err}")))?;
        self.blockchain
            .apply_tx(tx.clone())
            .map_err(|err| WalletError::Rejected(err.to_string()))?;
        if let Some(hook) = &self.submit_hook {
            hook(&tx);
        }
        Ok(format!("0x{}", hex::encode(txid(&tx))))
    }

    fn calldata(method: &str, args: &[String]) -> Vec<u8> {
        let mut data = blake3::hash(method.as_bytes()).as_bytes()[..4].to_vec();
        for arg in args {
            data.extend_from_slice(arg.as_bytes());
        }
        data
    }

    /// Fee fields for internal AA contract calls: zero before SCIP-3 fee-market
    /// activation, otherwise the deterministic standard preset.
    fn call_fee_fields(&self) -> (u64, u64) {
        let quote = self.fee_quote();
        if quote.active {
            (quote.presets.standard, quote.suggested_tip_per_gas)
        } else {
            (0, 0)
        }
    }

    /// S5-ui-P02: signed contract call with an explicit gas budget, accepting
    /// both EOA and 32-byte contract addresses.
    pub fn submit_call_with_gas(
        &self,
        to: &str,
        method: &str,
        args: &[String],
        value: u64,
        gas_limit: u64,
    ) -> Result<TxHash, WalletError> {
        if strangecoin_core::address::decode_any_address(to.trim(), self.network_id).is_err() {
            return Err(WalletError::InvalidAddress(to.to_string()));
        }
        let from = self.session_address();
        if from.is_empty() {
            return Err(WalletError::Backend("wallet is not unlocked".into()));
        }
        let nonce = self.blockchain.get_nonce(&from).saturating_add(1);
        let mut tx = Transaction::call(
            &from,
            to.trim(),
            Self::calldata(method, args),
            value,
            gas_limit,
            nonce,
            self.network_id,
        );
        if let Transaction::Call(call) = &mut tx {
            let (max_fee, tip) = self.call_fee_fields();
            call.max_fee_per_gas = max_fee;
            call.max_priority_fee_per_gas = tip;
        }
        self.sign_and_admit(tx)
    }

    /// S5-ui-P02: sign and admit a real `Transaction::Create` carrying WASM/WAT
    /// code, returning `(txid, derived_contract_address)`. Used by the AA UX
    /// adapter to deploy the session-key validator and social-recovery modules
    /// on devnet/regtest. No fabricated contract address.
    pub fn submit_create(
        &self,
        init_code: Vec<u8>,
        value: u64,
    ) -> Result<(TxHash, String), WalletError> {
        let from = self.session_address();
        if from.is_empty() {
            return Err(WalletError::Backend("wallet is not unlocked".into()));
        }
        let nonce = self.blockchain.get_nonce(&from).saturating_add(1);
        let mut tx =
            Transaction::create(&from, init_code, Vec::new(), value, nonce, self.network_id);
        if let Transaction::Create(create) = &mut tx {
            let (max_fee, tip) = self.call_fee_fields();
            create.max_fee_per_gas = max_fee;
            create.max_priority_fee_per_gas = tip;
        }
        let txid = self.sign_and_admit(tx)?;
        let address =
            strangecoin_core::address::derive_contract_address(&from, nonce, self.network_id)
                .map_err(|err| WalletError::Backend(format!("contract address: {err}")))?;
        Ok((txid, address))
    }
}

impl WalletBackend for InProcessWalletBackend {
    fn wallet_address(&self) -> String {
        self.session_address()
    }

    fn validate_address(&self, address: &str) -> bool {
        match decode_address(address.trim()) {
            Ok((_, network_id)) => network_id == self.network_id,
            Err(_) => false,
        }
    }

    fn get_balance(&self, address: &str) -> Result<u64, WalletError> {
        Ok(self.blockchain.get_balance(address))
    }

    fn recent_transactions(
        &self,
        address: &str,
        limit: usize,
    ) -> Result<Vec<TxRecord>, WalletError> {
        let mut out = Vec::new();
        for tx in self.blockchain.mempool_transactions() {
            if tx.sender() == address || tx.receiver() == Some(address) {
                out.push(self.record(&tx, None, 0));
                if out.len() >= limit {
                    return Ok(out);
                }
            }
        }

        let engine = self.blockchain.storage_engine();
        let tip = self.blockchain.tip().map(|b| b.index).unwrap_or(0);
        for height in (0..=tip).rev() {
            let raw = engine
                .get(Cf::Blocks, &block_by_height_key(height))
                .ok()
                .flatten();
            let Some(raw) = raw else { continue };
            let Ok(block) = deserialize_block(&raw) else {
                continue;
            };
            for tx in block.transactions.iter().rev() {
                if tx.sender() == address || tx.receiver() == Some(address) {
                    out.push(self.record(tx, Some(height), block.timestamp));
                    if out.len() >= limit {
                        return Ok(out);
                    }
                }
            }
        }
        Ok(out)
    }

    fn get_transaction(&self, txid_hex: &str) -> Result<Option<TxRecord>, WalletError> {
        let bytes = hex::decode(txid_hex.strip_prefix("0x").unwrap_or(txid_hex))
            .map_err(|err| WalletError::Backend(format!("bad txid hex: {err}")))?;
        let id: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| WalletError::Backend("txid must be 32 bytes".into()))?;
        let Some(tx) = self.blockchain.get_tx(&id) else {
            return Ok(None);
        };
        let height = self.blockchain.tx_location(&id).map(|(h, _)| h);
        let timestamp = height
            .and_then(|h| {
                self.blockchain
                    .storage_engine()
                    .get(Cf::Blocks, &block_by_height_key(h))
                    .ok()
                    .flatten()
            })
            .and_then(|raw| deserialize_block(&raw).ok())
            .map(|block| block.timestamp)
            .unwrap_or(0);
        Ok(Some(self.record(&tx, height, timestamp)))
    }

    fn deployed_contracts(&self) -> Result<Vec<ContractRecord>, WalletError> {
        let mut contracts = Vec::new();
        for address in self.blockchain.account_keys() {
            let Some(account) = self.blockchain.get_account(&address) else {
                continue;
            };
            if !account.is_contract() {
                continue;
            }
            // No indexer yet (S4-core-P07): ABI cannot be recovered from the
            // chain. Offer the two generic entry points so Read/Write remain
            // usable, with an honest empty ABI viewer body.
            contracts.push(ContractRecord {
                name: format!("Contract {}", address.chars().take(10).collect::<String>()),
                address,
                abi: String::new(),
                methods: vec![
                    AbiMethod {
                        name: "call".to_string(),
                        inputs: Vec::new(),
                        read_only: true,
                    },
                    AbiMethod {
                        name: "send".to_string(),
                        inputs: Vec::new(),
                        read_only: false,
                    },
                ],
            });
        }
        Ok(contracts)
    }

    fn call_contract(
        &self,
        address: &str,
        method: &str,
        args: &[String],
    ) -> Result<Vec<u8>, WalletError> {
        let data = Self::calldata(method, args);
        crate::blockchain::read_only::read_only_call(
            &self.blockchain,
            address,
            data,
            BLOCK_GAS_LIMIT / 4,
        )
        .map(|result| result.return_data)
        .map_err(|err| WalletError::Backend(format!("{err:?}")))
    }

    fn fee_quote(&self) -> FeeQuote {
        chain_fee_quote(&self.blockchain)
    }

    fn submit_transaction(&self, to: &str, amount: u64, fee: u64) -> Result<TxHash, WalletError> {
        self.submit_transaction_with_fee(to, amount, fee, 0)
    }

    fn submit_transaction_with_fee(
        &self,
        to: &str,
        amount: u64,
        max_fee: u64,
        tip: u64,
    ) -> Result<TxHash, WalletError> {
        if !self.validate_address(to) {
            return Err(WalletError::InvalidAddress(to.to_string()));
        }
        if amount == 0 {
            return Err(WalletError::InvalidAmount("amount must be positive".into()));
        }
        let from = self.session_address();
        if from.is_empty() {
            return Err(WalletError::Backend("wallet is not unlocked".into()));
        }
        let nonce = self.blockchain.get_nonce(&from).saturating_add(1);
        let mut tx = Transaction::transfer(&from, to.trim(), amount, nonce, self.network_id);
        if let Transaction::Transfer(transfer) = &mut tx {
            transfer.max_fee_per_gas = max_fee;
            transfer.max_priority_fee_per_gas = tip;
        }
        self.sign_and_admit(tx)
    }

    fn submit_call(
        &self,
        to: &str,
        method: &str,
        args: &[String],
        value: u64,
    ) -> Result<TxHash, WalletError> {
        self.submit_call_with_gas(to, method, args, value, BLOCK_GAS_LIMIT / 4)
    }
}

// ---------------------------------------------------------------------------
// UI-P04: in-process dashboard / transaction-audit adapters.
// ---------------------------------------------------------------------------

use crate::events::NodeEvent;
use std::collections::HashSet;
use strangecoin_core::vm::Receipt;
use strangecoin_core::{serialize_state_witness, StateWitness, Transaction as CoreTransaction};
use strangecoin_net::PeerManager;
use strangecoin_ui::{
    BlockRow, DashboardBackend, DashboardSnapshot, MempoolRow, PeerRow, SyncStatus,
    TxDetailBackend, TxDetailData, TxEventLog, TxOverview, TxReceipt, TxVerifyResult, WitnessProof,
};

/// Bounded, deterministic summary of the `NodeEvent` stream. The launcher
/// drains its `EventBus` receiver into this digest; the dashboard renders the
/// digest instead of consuming wall-clock timestamps.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EventDigest {
    pub blocks_applied: u64,
    pub reorgs: u64,
    pub tx_accepted: u64,
    pub tx_rejected: u64,
    pub peer_score_changes: u64,
    pub state_persisted: u64,
    pub last_height: u64,
}

impl EventDigest {
    pub fn apply(&mut self, event: &NodeEvent) {
        match event {
            NodeEvent::BlockApplied { height, .. } => {
                self.blocks_applied += 1;
                self.last_height = *height;
            }
            NodeEvent::BlockReorged { .. } => self.reorgs += 1,
            NodeEvent::TxAccepted { .. } => self.tx_accepted += 1,
            NodeEvent::TxRejected { .. } => self.tx_rejected += 1,
            NodeEvent::PeerScoreChanged { .. } => self.peer_score_changes += 1,
            NodeEvent::StatePersisted { height } => {
                self.state_persisted += 1;
                self.last_height = *height;
            }
            NodeEvent::SyncProgress { local_height, .. } => {
                self.last_height = *local_height;
            }
            NodeEvent::MiningStarted | NodeEvent::MiningFinished => {}
            // S5-mcp-P02: UserOp lifecycle feeds MCP subscriptions, not the
            // operator dashboard counters.
            NodeEvent::UserOpLifecycle { .. } => {}
            // S5-core-P02: governance activation is not a dashboard counter.
            NodeEvent::TailEmissionActivated { .. } => {}
            #[cfg(feature = "indexer")]
            NodeEvent::AcpActivity { .. } => {}
            #[cfg(feature = "indexer")]
            NodeEvent::AcpLifecycle { .. } => {}
        }
    }
}

/// In-process implementation of `DashboardBackend` (ADR-0031 Amendment D).
/// Snapshots are pull-based; every value comes from node state, never from a
/// fabricated fixture. Fields that the chain does not expose (gas used, RBF
/// conflicts, queue depths, HELLO capabilities) are reported as empty/zero.
pub struct InProcessDashboardBackend {
    blockchain: Arc<BlockchainFacade>,
    peer_manager: Arc<PeerManager>,
    digest: Arc<Mutex<EventDigest>>,
}

impl InProcessDashboardBackend {
    pub fn new(blockchain: Arc<BlockchainFacade>, peer_manager: Arc<PeerManager>) -> Self {
        Self {
            blockchain,
            peer_manager,
            digest: Arc::new(Mutex::new(EventDigest::default())),
        }
    }

    pub fn digest_handle(&self) -> Arc<Mutex<EventDigest>> {
        Arc::clone(&self.digest)
    }

    pub fn record_event(&self, event: &NodeEvent) {
        if let Ok(mut digest) = self.digest.lock() {
            digest.apply(event);
        }
    }
}

fn hex_txid(tx: &CoreTransaction) -> String {
    format!("0x{}", hex::encode(txid(tx)))
}

fn chain_fee_quote(blockchain: &BlockchainFacade) -> FeeQuote {
    let Some(tip) = blockchain.tip() else {
        return FeeQuote::inactive();
    };
    let active = tip.consensus_version >= FEE_MARKET_CONSENSUS_VERSION;
    let tips: Vec<u64> = tip
        .transactions
        .iter()
        .filter(|tx| !tx.is_coinbase())
        .map(|tx| {
            effective_gas_price(tx, tip.base_fee_per_gas).saturating_sub(tip.base_fee_per_gas)
        })
        .collect();
    FeeQuote::from_tips(tip.base_fee_per_gas, tips, active)
}

fn ui_fee_breakdown(
    tx: &CoreTransaction,
    base_fee_per_gas: u64,
    receipt: Option<&Receipt>,
    active: bool,
) -> FeeBreakdown {
    let Some(receipt) = receipt else {
        return FeeBreakdown::default();
    };
    let effective_gas_price = effective_gas_price(tx, base_fee_per_gas);
    let gas_used = receipt.gas_used;
    let total_fees = if tx.is_coinbase() {
        0
    } else {
        effective_gas_price.saturating_mul(gas_used)
    };
    let (burned_fee, miner_tip) = decompose_fee(total_fees, base_fee_per_gas, gas_used);
    FeeBreakdown {
        max_fee_per_gas: tx.max_fee_per_gas(),
        max_priority_fee_per_gas: tx.max_priority_fee_per_gas(),
        base_fee_per_gas,
        effective_gas_price,
        gas_used,
        burned_fee,
        miner_tip,
        available: active,
    }
}

impl DashboardBackend for InProcessDashboardBackend {
    fn snapshot(&self) -> DashboardSnapshot {
        let chain = self.blockchain.chain_snapshot();
        let height = chain.last().map(|block| block.index).unwrap_or(0);
        let connected = self.peer_manager.connected_peers();
        let connected_set: HashSet<_> = connected.into_iter().collect();

        let peers: Vec<PeerRow> = self
            .peer_manager
            .all_peers_sorted()
            .into_iter()
            .map(|record| PeerRow {
                node_id: record.node_id.to_string(),
                addr: record.addr.to_string(),
                latency_ms: record.latency_ewma.as_millis() as u64,
                score: record.score,
                direction: if connected_set.contains(&record.node_id) {
                    "connected"
                } else {
                    "known"
                }
                .to_string(),
                capabilities: Vec::new(),
            })
            .collect();

        let tip_receipts = self.blockchain.tip_receipts();
        let mempool = self.blockchain.mempool_transactions();
        let total_fee = mempool.iter().map(|tx| tx.fee()).sum();
        let mempool_rows: Vec<MempoolRow> = mempool
            .iter()
            .map(|tx| MempoolRow {
                txid: hex_txid(tx),
                sender: tx.sender().to_string(),
                receiver: tx.receiver().unwrap_or("").to_string(),
                amount: tx.value(),
                fee: tx.fee(),
                gas: tx_gas_limit(tx),
                rbf_conflict: false,
            })
            .collect();

        let blocks: Vec<BlockRow> = chain
            .iter()
            .rev()
            .take(10)
            .map(|block| {
                let (gas_used, gas_source) = if block.index == height && !tip_receipts.is_empty() {
                    (tip_receipts.iter().map(|r| r.gas_used).sum(), "receipts")
                } else {
                    (
                        block
                            .transactions
                            .iter()
                            .filter(|tx| !tx.is_coinbase())
                            .map(tx_gas_limit)
                            .sum(),
                        "reservations",
                    )
                };
                BlockRow {
                    height: block.index,
                    hash: block.hash.clone(),
                    tx_count: block.transactions.len(),
                    gas_used,
                    gas_limit: BLOCK_GAS_LIMIT,
                    gas_target: (BLOCK_GAS_LIMIT / 2).max(1),
                    base_fee_per_gas: block.base_fee_per_gas,
                    gas_source,
                    miner: block
                        .transactions
                        .iter()
                        .find(|tx| tx.is_coinbase())
                        .and_then(|tx| tx.receiver())
                        .unwrap_or("")
                        .to_string(),
                    timestamp: block.timestamp,
                    txids: block.transactions.iter().map(hex_txid).collect(),
                }
            })
            .collect();

        let digest = self
            .digest
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        let state = if digest.reorgs > 0 {
            "catch-up"
        } else if digest.blocks_applied > 0 {
            "blocks"
        } else {
            "idle"
        };

        DashboardSnapshot {
            peers,
            sync: SyncStatus {
                current_height: height,
                tip_height: height,
                sync_percent: 100,
                headers_queue: 0,
                blocks_queue: 0,
                state: state.to_string(),
            },
            mempool: mempool_rows,
            mempool_count: self.blockchain.mempool_len(),
            blocks,
            total_fee,
            fee_quote: chain_fee_quote(&self.blockchain),
            fee_history_blocks: FEE_HISTORY_BLOCKS,
        }
    }
}

fn parse_txid(txid: &str) -> Result<[u8; 32], WalletError> {
    let stripped = txid.strip_prefix("0x").unwrap_or(txid);
    let bytes = hex::decode(stripped)
        .map_err(|_| WalletError::InvalidAddress(format!("invalid txid `{txid}`")))?;
    let array: [u8; 32] = bytes
        .try_into()
        .map_err(|_| WalletError::InvalidAddress(format!("txid must be 32 bytes: `{txid}`")))?;
    Ok(array)
}

fn ui_status(status: strangecoin_core::vm::TxStatus) -> strangecoin_ui::TxStatus {
    match status {
        strangecoin_core::vm::TxStatus::Success => strangecoin_ui::TxStatus::Success,
        // S5-core-P04: sealed-path statuses are non-success in the UI seam
        // (the agent/explorer surfaces carry the typed detail separately).
        strangecoin_core::vm::TxStatus::Reverted
        | strangecoin_core::vm::TxStatus::OutOfGas
        | strangecoin_core::vm::TxStatus::Failed
        | strangecoin_core::vm::TxStatus::SealedPending
        | strangecoin_core::vm::TxStatus::SealedInvalid => strangecoin_ui::TxStatus::Failed,
    }
}

fn tx_events(receipt: &Receipt) -> Vec<TxEventLog> {
    receipt
        .logs
        .iter()
        .map(|log| TxEventLog {
            address: log.address.clone(),
            topics: log
                .topics
                .iter()
                .map(|topic| format!("0x{}", hex::encode(topic)))
                .collect(),
            data: format!("0x{}", hex::encode(&log.data)),
        })
        .collect()
}

/// In-process implementation of `TxDetailBackend` (ADR-0031 Amendment D).
/// Receipts are tip-only and derived; witnesses are block-level and built
/// lazily in `verify` because `build_witness_for_block` replays the chain.
pub struct InProcessTxDetailBackend {
    blockchain: Arc<BlockchainFacade>,
}

impl InProcessTxDetailBackend {
    pub fn new(blockchain: Arc<BlockchainFacade>) -> Self {
        Self { blockchain }
    }

    fn witness_proof(&self, witness: &StateWitness) -> WitnessProof {
        let mut proofs: Vec<_> = witness.proofs.iter().collect();
        proofs.sort_by_key(|(address, _)| *address);
        let account_proofs = proofs
            .iter()
            .map(|(address, proof)| {
                format!(
                    "{address}: balance={} nonce={} path={}",
                    proof.balance,
                    proof.nonce,
                    proof
                        .proof
                        .iter()
                        .map(hex::encode)
                        .collect::<Vec<_>>()
                        .join("")
                )
            })
            .collect();
        let storage_proofs = proofs
            .iter()
            .filter_map(|(address, proof)| {
                proof
                    .storage_root
                    .map(|root| format!("{address}: storage_root=0x{}", hex::encode(root)))
            })
            .collect();
        WitnessProof {
            pre_state_root: format!("0x{}", hex::encode(witness.pre_state_root)),
            account_proofs,
            storage_proofs,
            raw: format!("0x{}", hex::encode(serialize_state_witness(witness))),
            available: true,
        }
    }
}

impl TxDetailBackend for InProcessTxDetailBackend {
    fn load(&self, txid: &str) -> Result<TxDetailData, WalletError> {
        let id = parse_txid(txid)?;
        let location = self.blockchain.tx_location(&id);
        let transaction = self
            .blockchain
            .get_tx(&id)
            .or_else(|| self.blockchain.mempool_tx(&id))
            .ok_or_else(|| WalletError::NotFound(txid.to_string()))?;

        let chain = self.blockchain.chain_snapshot();
        let block_at_height =
            location.and_then(|(height, _)| chain.iter().find(|block| block.index == height));
        let timestamp = block_at_height.map(|block| block.timestamp).unwrap_or(0);
        let input = match &transaction {
            CoreTransaction::Call(call) => format!("0x{}", hex::encode(&call.data)),
            CoreTransaction::Sealed(sealed) => format!("0x{}", hex::encode(&sealed.ciphertext)),
            CoreTransaction::Reveal(reveal) => format!("0x{}", hex::encode(&reveal.plaintext)),
            _ => "0x".to_string(),
        };
        let mut overview = TxOverview {
            txid: hex_txid(&transaction),
            kind: match transaction {
                CoreTransaction::Transfer(_) => "transfer",
                CoreTransaction::Create(_) => "create",
                CoreTransaction::Call(_) => "call",
                CoreTransaction::Sealed(_) => "sealed",
                CoreTransaction::Reveal(_) => "reveal",
                CoreTransaction::ValidatorDeposit(_) => "validator_deposit",
            }
            .to_string(),
            from: transaction.sender().to_string(),
            to: transaction.receiver().unwrap_or("").to_string(),
            amount: transaction.value(),
            fee: transaction.fee(),
            gas_used: 0,
            status: if location.is_some() {
                strangecoin_ui::TxStatus::Success
            } else {
                strangecoin_ui::TxStatus::Pending
            },
            block_height: location.map(|(height, _)| height),
            timestamp,
            input,
            fee_breakdown: FeeBreakdown::default(),
            sponsor: match &transaction {
                CoreTransaction::Call(call) if call.to == "0x08" => {
                    strangecoin_core::aa::decode_bundle(&call.data)
                        .ok()
                        .and_then(|ops| {
                            ops.iter().find_map(strangecoin_core::aa::paymaster_address)
                        })
                }
                _ => None,
            },
        };

        let receipt = self
            .blockchain
            .tip_receipts()
            .into_iter()
            .find(|candidate| candidate.txid == id);
        let breakdown = ui_fee_breakdown(
            &transaction,
            block_at_height.map(|b| b.base_fee_per_gas).unwrap_or(0),
            receipt.as_ref(),
            block_at_height.is_some_and(|b| b.consensus_version >= FEE_MARKET_CONSENSUS_VERSION),
        );
        let (receipt_data, events) = match receipt {
            Some(receipt) => {
                let events = tx_events(&receipt);
                (
                    TxReceipt {
                        status: ui_status(receipt.status),
                        gas_used: receipt.gas_used,
                        gas_limit: tx_gas_limit(&transaction),
                        logs: events.clone(),
                        revert_reason: (receipt.status != strangecoin_core::vm::TxStatus::Success)
                            .then(|| format!("{:?}", receipt.status)),
                        available: true,
                    },
                    events,
                )
            }
            None => (
                TxReceipt {
                    status: strangecoin_ui::TxStatus::Pending,
                    gas_used: 0,
                    gas_limit: 0,
                    logs: Vec::new(),
                    revert_reason: None,
                    available: false,
                },
                Vec::new(),
            ),
        };

        overview.gas_used = breakdown.gas_used;
        overview.fee_breakdown = breakdown;
        Ok(TxDetailData {
            overview: Some(overview),
            receipt: Some(receipt_data),
            witness: None,
            events,
        })
    }

    fn verify(&self, txid: &str) -> Result<TxVerifyResult, WalletError> {
        let id = parse_txid(txid)?;
        let (height, _) = self
            .blockchain
            .tx_location(&id)
            .ok_or_else(|| WalletError::Rejected("transaction is not confirmed".to_string()))?;
        let witness = self
            .blockchain
            .build_witness_for_block(height)
            .map_err(|err| WalletError::Backend(err.to_string()))?;
        let chain = self.blockchain.chain_snapshot();
        let base = chain.first().map(|block| block.index).unwrap_or(0);
        let index = height
            .checked_sub(base)
            .ok_or_else(|| WalletError::Backend("witness height precedes chain base".to_string()))?
            as usize;
        let block = chain
            .get(index)
            .ok_or_else(|| WalletError::Backend("witness height out of range".to_string()))?;
        let proof = self.witness_proof(&witness);
        let (verified, message) = match self
            .blockchain
            .verify_incoming_block_with_witness(block, &witness)
        {
            Ok(()) => (true, "verified".to_string()),
            Err(err) => (false, err.to_string()),
        };
        Ok(TxVerifyResult {
            verified,
            message,
            witness: Some(proof),
        })
    }
}

// ---------------------------------------------------------------------------
// UI-P05: in-process agent activity / operator settings adapters.
// ---------------------------------------------------------------------------

use crate::config::Config;
use std::fs;
use std::time::{Duration, Instant};
use strangecoin_net::peer::BanReason;
use strangecoin_ui::{
    AcpSessionRow, AcpSettings, ActivityEventType, ActivityRecord, AgentActivityBackend,
    ConfigSettings, KeystoreEntry, KeystoreSettings, McpSettings, NetworkSettings, SettingsBackend,
    SettingsPeerRow, SettingsSnapshot,
};

const MAX_ACTIVITY_ROWS: usize = 64;
const RECENT_BLOCKS: usize = 16;

/// Activity feed derived from local chain/mempool state for the UI. This is
/// deliberately independent from the JSON-RPC `agent_getActivity`: AI-P06
/// serves that method from the node's `ActivityIndex` (the Stage 4 indexer)
/// with a typed error when unavailable. UI-only surfaces without a data
/// source (indexer ACP events) stay `available: false` instead of being
/// presented as telemetry. Sponsor activity is live since ADR-0032: no
/// `sponsor_tx` row is fabricated when there is no sponsorship record.
pub struct InProcessAgentActivityBackend {
    blockchain: Arc<BlockchainFacade>,
}

impl InProcessAgentActivityBackend {
    pub fn new(blockchain: Arc<BlockchainFacade>) -> Self {
        Self { blockchain }
    }

    fn unavailable_row(
        index: usize,
        event_type: ActivityEventType,
        details: &str,
    ) -> ActivityRecord {
        ActivityRecord {
            id: format!("activity-unavailable-{index:02}"),
            timestamp: 0,
            agent_address: String::new(),
            event_type,
            details: details.to_string(),
            txid: None,
            acp_message: None,
            available: false,
        }
    }
}

impl AgentActivityBackend for InProcessAgentActivityBackend {
    fn activities(&self) -> Result<Vec<ActivityRecord>, WalletError> {
        let chain = self.blockchain.chain_snapshot();
        let mut rows: Vec<ActivityRecord> = chain
            .iter()
            .rev()
            .take(RECENT_BLOCKS)
            .flat_map(|block| {
                block
                    .transactions
                    .iter()
                    .filter(|tx| !tx.is_coinbase())
                    .map(move |tx| ActivityRecord {
                        id: hex_txid(tx),
                        timestamp: block.timestamp,
                        agent_address: tx.sender().to_string(),
                        event_type: ActivityEventType::Transfer,
                        details: format!(
                            "{} -> {} ({})",
                            tx.sender(),
                            tx.receiver().unwrap_or(""),
                            tx.value()
                        ),
                        txid: Some(hex_txid(tx)),
                        acp_message: None,
                        available: true,
                    })
            })
            .collect();

        for tx in self.blockchain.mempool_transactions() {
            if tx.is_coinbase() {
                continue;
            }
            rows.push(ActivityRecord {
                id: hex_txid(&tx),
                timestamp: 0,
                agent_address: tx.sender().to_string(),
                event_type: ActivityEventType::Transfer,
                details: format!("pending: {}", tx.receiver().unwrap_or("")),
                txid: Some(hex_txid(&tx)),
                acp_message: None,
                available: true,
            });
        }

        rows.push(Self::unavailable_row(
            0,
            ActivityEventType::AcpNegotiate,
            "ACP activity requires the Stage-4 indexer",
        ));
        rows.push(Self::unavailable_row(
            1,
            ActivityEventType::AcpTask,
            "ACP activity requires the Stage-4 indexer",
        ));
        rows.push(Self::unavailable_row(
            2,
            ActivityEventType::AcpSettle,
            "ACP activity requires the Stage-4 indexer",
        ));
        rows.push(Self::unavailable_row(
            3,
            ActivityEventType::AcpRevoke,
            "ACP activity requires the Stage-4 indexer",
        ));
        rows.push(Self::unavailable_row(
            4,
            ActivityEventType::BatchedTx,
            "batch activity requires agent_getActivity wiring",
        ));
        rows.sort_by(|left, right| {
            right
                .timestamp
                .cmp(&left.timestamp)
                .then_with(|| left.id.cmp(&right.id))
        });
        rows.truncate(MAX_ACTIVITY_ROWS);
        Ok(rows)
    }
}

/// Operator settings surface backed by the node's loaded config, peer manager
/// and keystore directory. Runtime-only toggles (MCP/ACP, seed rotation) fail
/// closed with an explicit "requires config.toml + restart" error instead of
/// pretending to reconfigure a live node.
pub struct InProcessSettingsBackend {
    config: Option<Config>,
    config_path: PathBuf,
    peer_manager: Arc<PeerManager>,
    data_dir: PathBuf,
    network_id: u32,
}

impl InProcessSettingsBackend {
    pub fn new(
        config: Option<Config>,
        config_path: PathBuf,
        peer_manager: Arc<PeerManager>,
        data_dir: PathBuf,
        network_id: u32,
    ) -> Self {
        Self {
            config,
            config_path,
            peer_manager,
            data_dir,
            network_id,
        }
    }

    fn resolve_node_id(&self, node_id: &str) -> Option<strangecoin_net::NodeId> {
        self.peer_manager
            .all_peers_sorted()
            .into_iter()
            .find(|record| record.node_id.to_string() == node_id)
            .map(|record| record.node_id)
    }
}

impl SettingsBackend for InProcessSettingsBackend {
    fn snapshot(&self) -> SettingsSnapshot {
        let (listen_addr, seeds, max_peers, network_id) = match &self.config {
            Some(config) => (
                config.network.listen_addr.to_string(),
                config
                    .network
                    .seeds
                    .iter()
                    .map(|seed| seed.to_string())
                    .collect(),
                config.network.max_peers as u32,
                config.network_id.to_string(),
            ),
            None => (String::new(), Vec::new(), 0, self.network_id.to_string()),
        };

        let mut peers: Vec<SettingsPeerRow> = self
            .peer_manager
            .all_peers_sorted()
            .into_iter()
            .map(|record| SettingsPeerRow {
                node_id: record.node_id.to_string(),
                addr: record.addr.to_string(),
                score: record.score,
                banned: self.peer_manager.is_banned(&record.node_id),
            })
            .collect();
        peers.sort_by(|left, right| left.node_id.cmp(&right.node_id));
        peers.truncate(64);

        let keystore_paths = Wallet::list_keystores(&self.data_dir).unwrap_or_default();
        let mut operator: Vec<KeystoreEntry> = keystore_paths
            .iter()
            .filter_map(|path| {
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(|stem| KeystoreEntry {
                        label: stem.to_string(),
                        address: String::new(),
                        kind: "encrypted".to_string(),
                    })
            })
            .collect();
        operator.sort_by(|left, right| left.label.cmp(&right.label));

        let (mcp_enabled, mcp_transport, mcp_listen, acp_enabled) = match &self.config {
            Some(config) => (
                config.mcp.enabled,
                config.mcp.transport.clone(),
                config.mcp.http_listen.clone(),
                !config.acp.escrow_contract.is_empty(),
            ),
            None => (false, "stdio".to_string(), String::new(), false),
        };

        SettingsSnapshot {
            network: NetworkSettings {
                listen_addr,
                seeds,
                max_peers,
                network_id,
            },
            peers,
            keystore: KeystoreSettings {
                operator,
                agents: Vec::new(),
                available: false,
                note: "operator/agent keystore isolation is design-only (ADR-0028)".to_string(),
            },
            config: ConfigSettings {
                raw: fs::read_to_string(&self.config_path).unwrap_or_default(),
                validation: String::new(),
            },
            mcp: McpSettings {
                enabled: mcp_enabled,
                transport: mcp_transport,
                http_listen: mcp_listen,
                clients: Vec::new(),
                available: false,
                note: "no connected-client registry".to_string(),
            },
            acp: AcpSettings {
                enabled: acp_enabled,
                sessions: Vec::<AcpSessionRow>::new(),
                available: false,
                note: "no live ACP session registry".to_string(),
            },
        }
    }

    fn validate_config(&self, raw: &str) -> Result<(), String> {
        toml::from_str::<Config>(raw)
            .map(|_| ())
            .map_err(|err| format!("invalid config.toml: {err}"))
    }

    fn save_config(&self, raw: &str) -> Result<(), String> {
        self.validate_config(raw)?;
        fs::write(&self.config_path, raw).map_err(|err| format!("config write failed: {err}"))
    }

    fn set_peer_ban(&self, node_id: &str, banned: bool) -> Result<(), String> {
        let id = self
            .resolve_node_id(node_id)
            .ok_or_else(|| format!("unknown peer: {node_id}"))?;
        if banned {
            let until = Instant::now() + Duration::from_secs(30 * 24 * 60 * 60);
            if !self
                .peer_manager
                .ban_peer(id, BanReason::Manual, until, true)
            {
                return Err(format!("peer already banned: {node_id}"));
            }
        } else if !self.peer_manager.unban_peer(&id) {
            return Err(format!("peer is not banned: {node_id}"));
        }
        Ok(())
    }

    fn add_seed(&self, _addr: &str) -> Result<(), String> {
        Err("seed changes require config.toml and a node restart".to_string())
    }

    fn set_mcp_enabled(&self, _enabled: bool) -> Result<(), String> {
        Err("MCP toggle requires config.toml and a node restart".to_string())
    }

    fn set_acp_enabled(&self, _enabled: bool) -> Result<(), String> {
        Err("ACP toggle requires config.toml and a node restart".to_string())
    }
}

// ---------------------------------------------------------------------------
// S5-ui-P02 (ADR-0036 Amendment G): wallet-side AA UX adapter.
// ---------------------------------------------------------------------------

use strangecoin_core::aa::{
    paymaster_address, session_key_in_scope, social_recovery_approved,
    ACCOUNT_ABSTRACTION_CONSENSUS_VERSION,
};
use strangecoin_ui::{
    AaBackend, PaymasterQuotaView, RecoveryGuardian, RecoveryState, SessionKeyRecord,
    UserOpLifecycleRow,
};

const MAX_AA_LIFECYCLE_ROWS: usize = 256;
const MAX_AA_SESSION_KEYS: usize = 32;
/// Bounded gas budget for wallet-side AA validator/recovery contract calls.
const AA_CALL_GAS_LIMIT: u64 = 8_000;

#[derive(Debug, Default)]
struct AaStore {
    keys: Vec<SessionKeyRecord>,
    next_key: u64,
    validator_contract: Option<String>,
    recovery_contract: Option<String>,
    guardians: Vec<String>,
    threshold: u32,
    lifecycle: Vec<UserOpLifecycleRow>,
}

/// In-process `AaBackend` (ADR-0036 Amendment G).
///
/// Session keys are **wallet-side delegations**, anchored to real on-chain
/// WAT validator/recovery contract calls on devnet/regtest; there is no
/// protocol-level session-key registry. Scope `(target, method)` and
/// block-height TTL are checked with `core::aa::session_key_in_scope`, and
/// guardian approvals with `core::aa::social_recovery_approved` before any
/// recovery transaction is admitted. Every unavailable branch fails closed.
pub struct InProcessAaBackend {
    blockchain: Arc<BlockchainFacade>,
    wallet: Arc<InProcessWalletBackend>,
    store: Arc<Mutex<AaStore>>,
}

impl InProcessAaBackend {
    pub fn new(blockchain: Arc<BlockchainFacade>, wallet: Arc<InProcessWalletBackend>) -> Self {
        Self {
            blockchain,
            wallet,
            store: Arc::new(Mutex::new(AaStore::default())),
        }
    }

    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, AaStore>, WalletError> {
        self.store
            .lock()
            .map_err(|_| WalletError::Backend("AA store lock poisoned".into()))
    }

    /// Check SCIP-6 activation at the tip and wallet unlock; returns tip height.
    fn aa_height(&self) -> Result<u64, WalletError> {
        let tip = self.blockchain.tip().ok_or(WalletError::NotImplemented(
            "AA requires an initialized chain",
        ))?;
        if tip.consensus_version < ACCOUNT_ABSTRACTION_CONSENSUS_VERSION {
            return Err(WalletError::NotImplemented(
                "Account Abstraction requires SCIP-6 activation (consensus_version >= 5)",
            ));
        }
        if self.wallet.wallet_address().is_empty() {
            return Err(WalletError::Backend("wallet is not unlocked".into()));
        }
        Ok(tip.index)
    }

    /// Fold a `NodeEvent` into the bounded, height-keyed lifecycle digest.
    pub fn record_event(&self, event: &NodeEvent) {
        let NodeEvent::UserOpLifecycle {
            hash_hex,
            state,
            height,
            sender,
            nonce: _,
            reason,
        } = event
        else {
            return;
        };
        let state = match state.as_str() {
            "submitted" => "submitted",
            "pooled" => "pooled",
            "bundled" => "bundled",
            "included" => "included",
            "rejected" => "rejected",
            _ => return,
        };
        let Ok(mut store) = self.lock_store() else {
            return;
        };
        let sponsor = decode_hash_hex(hash_hex).and_then(|id| {
            self.blockchain
                .user_op_by_hash(&id)
                .and_then(|op| paymaster_address(&op))
        });
        let row = UserOpLifecycleRow {
            hash: hash_hex.clone(),
            state,
            height: *height,
            sender: sender.clone(),
            reason: reason.clone(),
            sponsor,
        };
        let key = (row.hash.clone(), row.state, row.height, row.reason.clone());
        let exists = store
            .lifecycle
            .iter()
            .any(|old| (old.hash.clone(), old.state, old.height, old.reason.clone()) == key);
        if !exists {
            store.lifecycle.push(row);
            store.lifecycle.sort_by(|a, b| {
                b.height
                    .cmp(&a.height)
                    .then_with(|| a.hash.cmp(&b.hash))
                    .then_with(|| a.state.cmp(b.state))
            });
            if store.lifecycle.len() > MAX_AA_LIFECYCLE_ROWS {
                store.lifecycle.truncate(MAX_AA_LIFECYCLE_ROWS);
            }
        }
    }

    /// Configure the devnet recovery contract and guardian signatures before
    /// invoking `submit_recovery`. Operator/test seam, not a UI mutation:
    /// signatures are verified by `core::aa::social_recovery_approved`.
    pub fn configure_recovery(
        &self,
        guardians: Vec<String>,
        threshold: u32,
        approvals: Vec<(String, Vec<u8>)>,
    ) -> Result<String, WalletError> {
        let height = self.aa_height()?;
        if threshold == 0 || threshold as usize > guardians.len() {
            return Err(WalletError::Rejected(
                "guardian threshold must be in 1..=guardians.len()".into(),
            ));
        }
        let mut sorted = guardians;
        sorted.sort();
        let message = blake3::hash(b"strangecoin-aa-social-recovery-v1")
            .as_bytes()
            .to_vec();
        if !social_recovery_approved(
            &sorted,
            threshold,
            &approvals,
            &message,
            self.blockchain.chain_id(),
        ) {
            return Err(WalletError::Rejected(
                "guardian signatures do not meet the threshold".into(),
            ));
        }
        let mut store = self.lock_store()?;
        store.guardians = sorted;
        store.threshold = threshold;
        let (txid, address) = self.deploy_recovery_contract(threshold, height)?;
        store.recovery_contract = Some(address);
        Ok(txid)
    }

    #[cfg(feature = "vm-wasm")]
    fn deploy_validator_contract(
        &self,
        valid_until_height: u64,
    ) -> Result<(String, String), WalletError> {
        let wat = strangecoin_vm_wasm::aa_contracts::session_key_validator_wat(valid_until_height);
        self.wallet.submit_create(wat.into_bytes(), 0)
    }

    #[cfg(not(feature = "vm-wasm"))]
    fn deploy_validator_contract(
        &self,
        _valid_until_height: u64,
    ) -> Result<(String, String), WalletError> {
        Err(WalletError::NotImplemented(
            "session-key validator requires the vm-wasm feature",
        ))
    }

    #[cfg(feature = "vm-wasm")]
    fn deploy_recovery_contract(
        &self,
        threshold: u32,
        _height: u64,
    ) -> Result<(String, String), WalletError> {
        let wat = strangecoin_vm_wasm::aa_contracts::social_recovery_wat(threshold);
        self.wallet.submit_create(wat.into_bytes(), 0)
    }

    #[cfg(not(feature = "vm-wasm"))]
    fn deploy_recovery_contract(
        &self,
        _threshold: u32,
        _height: u64,
    ) -> Result<(String, String), WalletError> {
        Err(WalletError::NotImplemented(
            "social-recovery contract requires the vm-wasm feature",
        ))
    }
}

fn decode_hash_hex(raw: &str) -> Option<[u8; 32]> {
    let bytes = hex::decode(raw.strip_prefix("0x").unwrap_or(raw)).ok()?;
    bytes.as_slice().try_into().ok()
}

fn parse_selector(raw: &str) -> Option<[u8; 4]> {
    let digits = raw.strip_prefix("0x").unwrap_or(raw);
    if digits.len() != 8 {
        return None;
    }
    let bytes = hex::decode(digits).ok()?;
    bytes.as_slice().try_into().ok()
}

impl AaBackend for InProcessAaBackend {
    fn session_keys(&self, height: u64) -> Result<Vec<SessionKeyRecord>, WalletError> {
        let store = self.lock_store()?;
        let mut keys: Vec<SessionKeyRecord> = store
            .keys
            .iter()
            .filter(|key| {
                !key.revoked && height >= key.created_height && height <= key.valid_until_height
            })
            .cloned()
            .collect();
        keys.sort_by(|a, b| a.id.cmp(&b.id));
        keys.truncate(MAX_AA_SESSION_KEYS);
        Ok(keys)
    }

    fn create_session_key(
        &self,
        target: &str,
        method: &str,
        ttl_blocks: u64,
    ) -> Result<SessionKeyRecord, WalletError> {
        let height = self.aa_height()?;
        if target.trim().is_empty() || ttl_blocks == 0 {
            return Err(WalletError::Rejected(
                "session key needs a target and positive height TTL".into(),
            ));
        }
        let selector = parse_selector(method)
            .ok_or_else(|| WalletError::Rejected("method must be a 4-byte hex selector".into()))?;
        let valid_until_height = height.saturating_add(ttl_blocks);
        if !session_key_in_scope(
            target.trim(),
            &selector,
            target.trim(),
            &selector,
            height,
            valid_until_height,
        ) {
            return Err(WalletError::Rejected("session key scope rejected".into()));
        }
        let (txid, contract) = self.deploy_validator_contract(valid_until_height)?;
        let mut store = self.lock_store()?;
        let id = format!("sk-{:02}", store.next_key + 1);
        store.next_key += 1;
        let record = SessionKeyRecord {
            id,
            label: format!("session-{}", store.next_key),
            target: target.trim().to_string(),
            method: hex::encode(selector),
            created_height: height,
            valid_until_height,
            revoked: false,
            txid: Some(txid),
        };
        store.validator_contract = Some(contract);
        store.keys.push(record.clone());
        Ok(record)
    }

    fn use_session_key(
        &self,
        id: &str,
        target: &str,
        method: &str,
        height: u64,
    ) -> Result<String, WalletError> {
        let store = self.lock_store()?;
        let record = store
            .keys
            .iter()
            .find(|key| key.id == id)
            .ok_or_else(|| WalletError::NotFound(id.to_string()))?;
        let selector = parse_selector(method).unwrap_or([0; 4]);
        if !session_key_in_scope(
            target,
            &selector,
            &record.target,
            &selector,
            height,
            record.valid_until_height,
        ) || record.method != hex::encode(selector)
        {
            return Err(WalletError::Rejected("session key out of scope".into()));
        }
        let contract = store
            .validator_contract
            .clone()
            .ok_or_else(|| WalletError::NotFound("session-key validator not deployed".into()))?;
        drop(store);
        self.wallet.submit_call_with_gas(
            &contract,
            "validateUserOp",
            &[id.to_string(), target.to_string(), method.to_string()],
            0,
            AA_CALL_GAS_LIMIT,
        )
    }

    fn revoke_session_key(&self, id: &str) -> Result<String, WalletError> {
        self.aa_height()?;
        let store = self.lock_store()?;
        if !store.keys.iter().any(|key| key.id == id) {
            return Err(WalletError::NotFound(id.to_string()));
        }
        let contract = store.validator_contract.clone();
        drop(store);
        let contract = contract
            .ok_or_else(|| WalletError::NotFound("session-key validator not deployed".into()))?;
        let txid = self.wallet.submit_call_with_gas(
            &contract,
            "revoke",
            &[id.to_string()],
            0,
            AA_CALL_GAS_LIMIT,
        )?;
        self.lock_store()?
            .keys
            .iter_mut()
            .find(|key| key.id == id)
            .ok_or_else(|| WalletError::NotFound(id.to_string()))?
            .revoked = true;
        Ok(txid)
    }

    fn recovery_state(&self) -> Result<RecoveryState, WalletError> {
        let store = self.lock_store()?;
        let available = store.recovery_contract.is_some() && store.threshold > 0;
        Ok(RecoveryState {
            guardians: store
                .guardians
                .iter()
                .map(|address| RecoveryGuardian {
                    address: address.clone(),
                    approved: false,
                })
                .collect(),
            threshold: store.threshold,
            approvals: 0,
            available,
        })
    }

    fn submit_recovery(
        &self,
        new_owner: &str,
        approvals: &[(String, String)],
    ) -> Result<String, WalletError> {
        let height = self.aa_height()?;
        let store = self.lock_store()?;
        let contract = store
            .recovery_contract
            .clone()
            .ok_or(WalletError::NotImplemented(
                "recovery contract not deployed",
            ))?;
        if new_owner.trim().is_empty() {
            return Err(WalletError::InvalidAddress(new_owner.to_string()));
        }
        let decoded: Vec<(String, Vec<u8>)> = approvals
            .iter()
            .filter_map(|(guardian, sig)| {
                hex::decode(sig.strip_prefix("0x").unwrap_or(sig))
                    .ok()
                    .map(|bytes| (guardian.clone(), bytes))
            })
            .collect();
        let message = blake3::hash(b"strangecoin-aa-social-recovery-v1")
            .as_bytes()
            .to_vec();
        if !social_recovery_approved(
            &store.guardians,
            store.threshold,
            &decoded,
            &message,
            self.blockchain.chain_id(),
        ) {
            return Err(WalletError::Rejected("guardian threshold not met".into()));
        }
        drop(store);
        let mut args = vec![new_owner.trim().to_string(), height.to_string()];
        for (guardian, sig) in approvals {
            args.push(guardian.clone());
            args.push(sig.clone());
        }
        self.wallet
            .submit_call_with_gas(&contract, "recover", &args, 0, AA_CALL_GAS_LIMIT)
    }

    fn userop_lifecycle(&self) -> Result<Vec<UserOpLifecycleRow>, WalletError> {
        let tip = self.blockchain.tip().map(|b| b.index).unwrap_or(0);
        let mut rows = self.lock_store()?.lifecycle.clone();
        for op in self.blockchain.user_op_pool_entries(MAX_AA_LIFECYCLE_ROWS) {
            let hash = format!("0x{}", hex::encode(op.hash()));
            if rows.iter().any(|row| row.hash == hash) {
                continue;
            }
            rows.push(UserOpLifecycleRow {
                hash,
                state: "pooled",
                height: tip,
                sender: Some(op.sender.clone()),
                reason: None,
                sponsor: paymaster_address(&op),
            });
        }
        rows.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| a.hash.cmp(&b.hash))
                .then_with(|| a.state.cmp(b.state))
        });
        rows.truncate(MAX_AA_LIFECYCLE_ROWS);
        Ok(rows)
    }

    fn paymaster(&self, agent: &str) -> Result<PaymasterQuotaView, WalletError> {
        let Some(snapshot) = BlockchainFacade::paymaster_policy(&self.blockchain) else {
            return Ok(PaymasterQuotaView {
                available: false,
                contract: String::new(),
                enabled: false,
                deposit_floor: 0,
                quota_window_blocks: 0,
                per_agent_quota: 0,
                quota_used: 0,
                deposit: None,
            });
        };
        let config = snapshot.config;
        let height = self.blockchain.tip().map(|b| b.index).unwrap_or(0);
        let (quota_used, deposit) = if agent.is_empty() {
            (0, None)
        } else {
            (
                snapshot
                    .quota
                    .used(agent, height, config.quota_window_blocks)
                    .unwrap_or(0),
                Some(BlockchainFacade::paymaster_deposit(
                    &self.blockchain,
                    &config.contract,
                    agent,
                )),
            )
        };
        Ok(PaymasterQuotaView {
            available: true,
            contract: config.contract,
            enabled: config.enabled,
            deposit_floor: config.deposit_floor,
            quota_window_blocks: config.quota_window_blocks,
            per_agent_quota: config.per_agent_quota,
            quota_used,
            deposit,
        })
    }
}

#[cfg(test)]
mod ui_p05_tests {
    use super::*;

    #[test]
    fn activity_adapter_marks_indexer_rows_as_unavailable_and_never_fabricates_sponsors() {
        let dir = std::env::temp_dir().join(format!(
            "strangecoin-ui-p05-activity-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let blockchain = crate::test_support::create_test_blockchain(&dir);
        let backend = InProcessAgentActivityBackend::new(Arc::new(blockchain));
        let activities = backend.activities().unwrap();
        assert_eq!(activities, backend.activities().unwrap());
        assert!(!activities
            .iter()
            .any(|row| row.event_type == ActivityEventType::SponsorTx));
        assert!(activities
            .iter()
            .any(|row| row.event_type == ActivityEventType::AcpSettle && !row.available));
    }

    #[test]
    fn settings_adapter_fails_runtime_toggles_closed() {
        let identity = strangecoin_net::NodeKeypair::from_seed([7; 32]);
        let peer_manager = Arc::new(PeerManager::new(
            strangecoin_net::peer::PeerManagerConfig::default(),
            identity,
        ));
        let backend = InProcessSettingsBackend::new(
            None,
            PathBuf::from("does-not-exist.toml"),
            peer_manager,
            PathBuf::from("does-not-exist-data"),
            3,
        );
        assert!(backend.add_seed("127.0.0.1:8333").is_err());
        assert!(backend.set_mcp_enabled(true).is_err());
        assert!(backend.set_acp_enabled(true).is_err());
        assert!(backend.set_peer_ban("unknown", true).is_err());
        assert!(backend.validate_config("not toml").is_err());
        let snapshot = backend.snapshot();
        assert!(!snapshot.keystore.available);
        assert!(!snapshot.mcp.available);
        assert!(!snapshot.acp.available);
        assert_eq!(snapshot.network.network_id, "3");
    }
}

#[cfg(test)]
mod ui_p04_tests {
    use super::*;

    #[test]
    fn event_digest_is_deterministic_and_bounded() {
        let mut digest = EventDigest::default();
        digest.apply(&NodeEvent::BlockApplied {
            height: 7,
            hash: "0xabc".to_string(),
        });
        digest.apply(&NodeEvent::TxAccepted {
            txid: "0x01".to_string(),
        });
        assert_eq!(digest.blocks_applied, 1);
        assert_eq!(digest.tx_accepted, 1);
        assert_eq!(digest.last_height, 7);
    }

    #[test]
    fn txid_parser_fails_closed() {
        assert!(parse_txid("0x1234").is_err());
        assert!(parse_txid("not-hex").is_err());
        assert_eq!(
            parse_txid(&format!("0x{}", "ab".repeat(32))).unwrap().len(),
            32
        );
    }
}
