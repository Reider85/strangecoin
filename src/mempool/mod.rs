pub mod encrypted;
pub mod traits;
pub mod userop;

use crate::consensus::verify_transaction;
use crate::error::StrangecoinError;
use crate::{AccountState, Transaction};
use std::collections::{BTreeMap, HashMap};
use strangecoin_core::consensus::{MAX_RBF_REPLACEMENTS, RBF_BPS_DENOMINATOR, RBF_MIN_DELTA_BPS};
use strangecoin_core::economics::fee_market::{
    effective_gas_price, tx_gas_limit, validate_tx_fee_fields,
};
use strangecoin_core::serialize::txid;

pub const MAX_PENDING_TXS: usize = 10_000;

pub type TxId = [u8; 32];

/// Р РµР·СѓР»СЊС‚Р°С‚ [`Mempool::insert`]: РѕР±С‹С‡РЅР°СЏ РІСЃС‚Р°РІРєР° РёР»Рё RBF-Р·Р°РјРµРЅР° СЃРѕ СЃРїРёСЃРєРѕРј
/// РІС‹С‚РµСЃРЅРµРЅРЅС‹С… txid (РґР»СЏ Р°РЅРѕРЅСЃР° `TxRejected { reason: Replaced }`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InsertOutcome {
    Accepted,
    Replaced(Vec<TxId>),
}

#[derive(Clone)]
pub struct Mempool {
    /// Network this pool accepts transactions for (BUG-S1-004): every
    /// inserted tx must carry this `chain_id`.
    chain_id: u32,
    txs: HashMap<TxId, Transaction>,
    by_sender: HashMap<String, BTreeMap<u64, TxId>>,
    /// РџРѕРєРѕР»РµРЅРёРµ С†РµРїРѕС‡РєРё Р·Р°РјРµРЅ: 0 вЂ” РёСЃС…РѕРґРЅР°СЏ tx, N вЂ” N-СЏ Р·Р°РјРµРЅР° РІ С†РµРїРѕС‡РєРµ.
    generations: HashMap<TxId, u32>,
    /// S5-core-P03: current base fee (updated from the committed tip). Used
    /// as the insert floor and for effective-price ordering; 0 before the
    /// first update (pre-activation chains have no fee floor).
    base_fee_per_gas: u64,
    fee_active: bool,
}

fn signed_len(tx: &Transaction) -> u64 {
    strangecoin_core::serialize::serialize_transaction_signed(tx).len() as u64
}

pub fn feerate_micro(tx: &Transaction, fee_active: bool) -> u64 {
    if fee_active {
        tx.max_priority_fee_per_gas()
    } else {
        1_000_000 / signed_len(tx).max(1)
    }
}

fn required_feerate_micro(old: &Transaction, fee_active: bool) -> u64 {
    if fee_active {
        old.max_priority_fee_per_gas() * (RBF_BPS_DENOMINATOR + RBF_MIN_DELTA_BPS)
            / RBF_BPS_DENOMINATOR
    } else {
        1_000_000 * (RBF_BPS_DENOMINATOR + RBF_MIN_DELTA_BPS)
            / (RBF_BPS_DENOMINATOR * signed_len(old).max(1))
    }
}

fn feerate_bump_ok(old: &Transaction, new: &Transaction, fee_active: bool) -> bool {
    if !fee_active {
        return signed_len(old) * RBF_BPS_DENOMINATOR
            >= signed_len(new) * (RBF_BPS_DENOMINATOR + RBF_MIN_DELTA_BPS);
    }
    let old_tip = old.max_priority_fee_per_gas();
    let new_tip = new.max_priority_fee_per_gas();
    new_tip > old_tip
        && new_tip * RBF_BPS_DENOMINATOR >= old_tip * (RBF_BPS_DENOMINATOR + RBF_MIN_DELTA_BPS)
}

impl Mempool {
    pub fn new(chain_id: u32) -> Self {
        Mempool {
            chain_id,
            txs: HashMap::new(),
            by_sender: HashMap::new(),
            generations: HashMap::new(),
            base_fee_per_gas: 0,
            fee_active: false,
        }
    }

    /// Update the fee floor from the committed tip (called after every
    /// commit/adoption). Deterministic: derived from the header, never from
    /// a clock or a fee oracle.
    pub fn set_base_fee(&mut self, base_fee_per_gas: u64) {
        self.base_fee_per_gas = base_fee_per_gas;
    }

    pub fn set_fee_active(&mut self, fee_active: bool) {
        self.fee_active = fee_active;
    }

    /// РљРѕРЅС„Р»РёРєС‚СѓСЋС‰РёРµ tx (С‚Р° Р¶Рµ sender + nonce) Рё РёС… Р·Р°РІРёСЃРёРјРѕСЃС‚Рё вЂ” tx С‚РѕР№ Р¶Рµ
    /// sender СЃ Р±РѕР»СЊС€РёРј nonce: РѕРЅРё РЅРµРІР°Р»РёРґРЅС‹ РїРѕСЃР»Рµ Р·Р°РјРµРЅС‹ РєРѕРЅС„Р»РёРєС‚Р° Рё РґРѕР»Р¶РЅС‹
    /// Р±С‹С‚СЊ РІС‹С‚РµСЃРЅРµРЅС‹ РІРјРµСЃС‚Рµ СЃ РЅРёРј. РџСѓСЃС‚РѕР№ РІРµРєС‚РѕСЂ вЂ” СЌС‚Рѕ РЅРµ Р·Р°РјРµРЅР°.
    pub fn find_replaceable(&self, tx: &Transaction) -> Vec<TxId> {
        let mut out = Vec::new();
        if let Some(map) = self.by_sender.get(tx.sender()) {
            if let Some(&conflict) = map.get(&tx.nonce()) {
                out.push(conflict);
                out.extend(map.range(tx.nonce() + 1..).map(|(_, id)| *id));
            }
        }
        out
    }

    pub fn insert(
        &mut self,
        tx: Transaction,
        account_state: &AccountState,
    ) -> Result<InsertOutcome, StrangecoinError> {
        // S5-core-P04 (ADR-0040 §6): the sealed path has its own pool; the
        // plain pool never accepts carriers or reveals along the normal
        // sender/nonce/RBF pipeline.
        if tx.is_sealed() {
            return Err(StrangecoinError::InvalidBlock(
                "sealed transaction requires the encrypted mempool path (sc_sendSealedTransaction)"
                    .into(),
            ));
        }
        if tx.is_reveal() {
            return Err(StrangecoinError::InvalidBlock(
                "reveal transactions are released by the trusted key holder at H + SEALED_REVEAL_DELAY"
                    .into(),
            ));
        }
        // S5-core-P07: a gas-free ValidatorDeposit uses the normal sender/
        // nonce/RBF pipeline; SCIP-7 activation is checked by the caller.
        let tx_id = txid(&tx);
        if self.txs.contains_key(&tx_id) {
            return Err(StrangecoinError::DuplicateTx);
        }

        verify_transaction(&tx)?;
        validate_tx_fee_fields(&tx, self.base_fee_per_gas, self.fee_active)?;

        if tx.chain_id() != self.chain_id {
            return Err(StrangecoinError::InvalidChainId {
                expected: self.chain_id,
                got: tx.chain_id(),
            });
        }

        let replaceable = self.find_replaceable(&tx);
        if replaceable.is_empty() {
            if self.txs.len() >= MAX_PENDING_TXS {
                return Err(StrangecoinError::MempoolFull(MAX_PENDING_TXS));
            }
            self.validate_against_pool(&tx, account_state, &[])?;
            self.store(tx_id, tx, 0);
            return Ok(InsertOutcome::Accepted);
        }

        // RBF-РїСѓС‚СЊ. Р’СЃРµ РїСЂРѕРІРµСЂРєРё вЂ” РґРѕ РєР°РєРёС…-Р»РёР±Рѕ РјСѓС‚Р°С†РёР№: РЅРµСѓРґР°С‡РЅР°СЏ Р·Р°РјРµРЅР° РЅРµ
        // РґРѕР»Р¶РЅР° РѕСЃС‚Р°РІР»СЏС‚СЊ РїРѕР»СѓРїСѓСЃС‚РѕР№ РїСѓР» (РёРЅР°С‡Рµ РІС‹С‚РµСЃРЅС‘РЅРЅС‹Рµ tx РїРѕС‚РµСЂСЏРЅС‹).
        let conflict_id = replaceable[0];
        let conflict_tx = self
            .txs
            .get(&conflict_id)
            .expect("mempool invariant: by_sender entry must be in txs");

        if !feerate_bump_ok(conflict_tx, &tx, self.fee_active) {
            return Err(StrangecoinError::RbfFeerateTooLow {
                needed: required_feerate_micro(conflict_tx, self.fee_active),
                got: feerate_micro(&tx, self.fee_active),
            });
        }

        let generation = self.generations.get(&conflict_id).copied().unwrap_or(0) + 1;
        if generation > MAX_RBF_REPLACEMENTS {
            return Err(StrangecoinError::RbfReplacementLimit(MAX_RBF_REPLACEMENTS));
        }

        // Nonce Рё Р±Р°Р»Р°РЅСЃ СЃС‡РёС‚Р°СЋС‚СЃСЏ СѓР¶Рµ Р±РµР· РІС‹С‚РµСЃРЅСЏРµРјС‹С… tx: РѕРЅРё РµС‰С‘ РІ РїСѓР»Рµ,
        // РїРѕСЌС‚РѕРјСѓ excluded = replaceable.
        self.validate_against_pool(&tx, account_state, &replaceable)?;

        for id in &replaceable {
            self.remove(id);
        }
        self.store(tx_id, tx, generation);

        Ok(InsertOutcome::Replaced(replaceable))
    }

    /// Nonce-С†РµРїРѕС‡РєР° Рё Р±Р°Р»Р°РЅСЃ РїСЂРѕС‚РёРІ РїСѓР»Р°, РЅРµ СЃС‡РёС‚Р°СЏ `excluded` (РІС‹С‚РµСЃРЅСЏРµРјС‹Рµ
    /// RBF-Р·Р°РјРµРЅРѕР№ tx вЂ” РёС… СЂР°СЃС…РѕРґС‹ Рё СЃР»РѕС‚С‹ nonce РїРµСЂРµСЃС‚Р°СЋС‚ СЃСѓС‰РµСЃС‚РІРѕРІР°С‚СЊ).
    fn validate_against_pool(
        &self,
        tx: &Transaction,
        account_state: &AccountState,
        excluded: &[TxId],
    ) -> Result<(), StrangecoinError> {
        let sender_map = self.by_sender.get(tx.sender());

        let pending_count = sender_map
            .map(|m| m.values().filter(|id| !excluded.contains(id)).count() as u64)
            .unwrap_or(0);
        // expected = account.nonce + 1 + pending_count; РїСЂР°РІРёР»Рѕ вЂ” core
        // validate_nonce (BUG-S0-025), РјР°РїРїРёРЅРі РѕС€РёР±РєРё С‡РµСЂРµР· From<CoreError>.
        strangecoin_core::consensus::validate_nonce(
            tx.nonce(),
            account_state.nonce().saturating_add(pending_count),
        )?;

        let pending_spent: u64 = sender_map
            .map(|m| {
                m.values()
                    .filter(|id| !excluded.contains(id))
                    .filter_map(|id| self.txs.get(id))
                    .map(|t| {
                        t.value()
                            .saturating_add(t.max_fee_per_gas().saturating_mul(tx_gas_limit(t)))
                    })
                    .sum()
            })
            .unwrap_or(0);
        let available = account_state.balance().saturating_sub(pending_spent);
        // Reserve the maximum fee up front, exactly as the core state
        // transition does (ADR-0039 В§4); the unused part is refunded on
        // inclusion.
        let required = tx
            .value()
            .saturating_add(tx.max_fee_per_gas().saturating_mul(tx_gas_limit(tx)));
        if required > available {
            return Err(StrangecoinError::InsufficientBalance {
                available,
                required,
            });
        }

        Ok(())
    }

    fn store(&mut self, tx_id: TxId, tx: Transaction, generation: u32) {
        self.by_sender
            .entry(tx.sender().to_string())
            .or_default()
            .insert(tx.nonce(), tx_id);
        self.txs.insert(tx_id, tx);
        self.generations.insert(tx_id, generation);
    }

    pub fn remove(&mut self, tx_id: &TxId) {
        self.generations.remove(tx_id);
        if let Some(tx) = self.txs.remove(tx_id) {
            if let Some(sender_map) = self.by_sender.get_mut(tx.sender()) {
                sender_map.remove(&tx.nonce());
                if sender_map.is_empty() {
                    self.by_sender.remove(tx.sender());
                }
            }
        }
    }

    /// РџРѕРєРѕР»РµРЅРёРµ Р·Р°РјРµРЅС‹ tx (0 вЂ” РЅРµ Р·Р°РјРµРЅР°). Р”Р»СЏ С‚РµСЃС‚РѕРІ/РґРёР°РіРЅРѕСЃС‚РёРєРё.
    pub fn generation(&self, tx_id: &TxId) -> Option<u32> {
        self.generations.get(tx_id).copied()
    }

    /// S5-core-P03: deterministic effective-price ordering (tip first, txid
    /// tie-break). Replaces randomized `HashMap` iteration order, which made
    /// block contents depend on process RNG.
    pub fn get_pending(&self, max_count: usize) -> Vec<Transaction> {
        let mut ordered: Vec<(&TxId, &Transaction)> = self.txs.iter().collect();
        ordered.sort_by(|(id_a, tx_a), (id_b, tx_b)| {
            effective_gas_price(tx_b, self.base_fee_per_gas)
                .cmp(&effective_gas_price(tx_a, self.base_fee_per_gas))
                .then_with(|| id_a.cmp(id_b))
        });
        ordered
            .into_iter()
            .take(max_count)
            .map(|(_, tx)| tx.clone())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.txs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.txs.is_empty()
    }

    pub fn contains(&self, tx_id: &TxId) -> bool {
        self.txs.contains_key(tx_id)
    }

    /// Рўx РїРѕ txid (S2-P13: gossip GET_DATA в†’ TX response С‡РµСЂРµР·
    /// `BlockchainView::mempool_tx`).
    pub fn get(&self, tx_id: &TxId) -> Option<&Transaction> {
        self.txs.get(tx_id)
    }

    pub fn transactions(&self) -> Vec<Transaction> {
        self.txs.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{generate_keypair, sign_transaction};
    use strangecoin_core::types::Account;

    const CHAIN: u32 = strangecoin_core::consensus::CHAIN_ID_REGTEST;

    fn funded_account(balance: u64, nonce: u64) -> Account {
        Account::eoa(balance, nonce)
    }

    #[test]
    fn transfer_accepted() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let outcome = pool.insert(tx, &funded_account(1_000, 0)).unwrap();
        assert_eq!(outcome, InsertOutcome::Accepted);
        assert_eq!(pool.len(), 1);
    }

    #[test]
    fn seeded_base_fee_does_not_enable_the_fee_gate_before_activation() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        pool.set_base_fee(512);
        assert!(!pool.fee_active);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        assert_eq!(
            pool.insert(tx, &funded_account(1_000, 0)).unwrap(),
            InsertOutcome::Accepted
        );
    }

    #[test]
    fn fee_cap_below_base_fee_rejected_after_activation() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        pool.set_base_fee(512);
        pool.set_fee_active(true);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(err, StrangecoinError::InvalidBlock(ref m) if m.contains("below base fee")),
            "{err:?}"
        );
    }

    #[test]
    fn priority_above_cap_is_rejected_even_before_activation() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN);
        if let Transaction::Transfer(ref mut inner) = tx {
            inner.max_priority_fee_per_gas = 1;
        }
        sign_transaction(&mut tx, &key);
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(err, StrangecoinError::InvalidBlock(ref m) if m.contains("invalid fee fields")),
            "{err:?}"
        );
    }

    #[test]
    fn create_accepted() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx =
            Transaction::create(&addr, vec![0x00, 0x61, 0x73, 0x6d], Vec::new(), 0, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let outcome = pool.insert(tx, &funded_account(1_000, 0)).unwrap();
        assert_eq!(outcome, InsertOutcome::Accepted);
    }

    #[test]
    fn call_accepted_with_gas_limit() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::call(&addr, "contract1", vec![1, 2, 3], 10, 100_000, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let outcome = pool.insert(tx, &funded_account(1_000, 0)).unwrap();
        assert_eq!(outcome, InsertOutcome::Accepted);
    }

    #[test]
    fn call_with_zero_gas_limit_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::call(&addr, "contract1", vec![], 0, 0, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(
                err,
                StrangecoinError::InvalidBlock(ref m) if m.contains("gas limit")
            ),
            "{err:?}"
        );
    }

    #[test]
    fn create_with_empty_init_code_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::create(&addr, Vec::new(), Vec::new(), 0, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(
                err,
                StrangecoinError::InvalidBlock(ref m) if m.contains("init_code")
            ),
            "{err:?}"
        );
    }

    #[test]
    fn replay_same_nonce_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        pool.insert(tx.clone(), &funded_account(1_000, 0)).unwrap();
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(matches!(err, StrangecoinError::DuplicateTx), "{err:?}");
    }

    #[test]
    fn equal_tip_replacement_is_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        pool.set_fee_active(true);
        let mut first = Transaction::transfer(&addr, "receiver1", 100, 1, CHAIN);
        sign_transaction(&mut first, &key);
        pool.insert(first, &funded_account(1_000, 0)).unwrap();
        let mut replay = Transaction::transfer(&addr, "receiver2", 100, 1, CHAIN);
        sign_transaction(&mut replay, &key);
        let err = pool.insert(replay, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(err, StrangecoinError::RbfFeerateTooLow { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn pre_activation_lower_length_feerate_replacement_is_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut first = Transaction::transfer(&addr, &"x".repeat(50), 100, 1, CHAIN);
        sign_transaction(&mut first, &key);
        pool.insert(first, &funded_account(1_000, 0)).unwrap();
        let mut replacement = Transaction::transfer(&addr, &"y".repeat(500), 100, 1, CHAIN);
        sign_transaction(&mut replacement, &key);
        let err = pool
            .insert(replacement, &funded_account(1_000, 0))
            .unwrap_err();
        assert!(
            matches!(err, StrangecoinError::RbfFeerateTooLow { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn cross_chain_rejected() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::transfer(&addr, "recipient", 100, 1, CHAIN + 1);
        sign_transaction(&mut tx, &key);
        let err = pool.insert(tx, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(err, StrangecoinError::InvalidChainId { .. }),
            "{err:?}"
        );
    }

    #[test]
    fn create_endowment_counts_against_balance() {
        let (addr, key) = generate_keypair();
        let mut pool = Mempool::new(CHAIN);
        let mut tx = Transaction::create(&addr, vec![1], Vec::new(), 900, 1, CHAIN);
        sign_transaction(&mut tx, &key);
        // balance 1000 >= endowment 900 вЂ” accepted.
        pool.insert(tx, &funded_account(1_000, 0)).unwrap();
        let mut tx2 = Transaction::create(&addr, vec![2], Vec::new(), 200, 2, CHAIN);
        sign_transaction(&mut tx2, &key);
        // balance 1000 - pending 900 = 100 < 200 вЂ” rejected.
        let err = pool.insert(tx2, &funded_account(1_000, 0)).unwrap_err();
        assert!(
            matches!(err, StrangecoinError::InsufficientBalance { .. }),
            "{err:?}"
        );
    }
}
