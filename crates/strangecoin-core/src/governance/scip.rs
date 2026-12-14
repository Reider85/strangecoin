use crate::consensus::{
    u256_add, u256_div, u256_from_u64, u256_le, CURRENT_CONSENSUS_VERSION, U256,
};
use crate::types::BlockHeader;
use std::collections::BTreeMap;
use std::fmt;

pub type Height = u64;
pub type ScipId = u32;

/// Number of blocks in an absolute-height SCIP signaling window
/// (ARCHITECT §8.1, ADR-0037). Windows are anchored at `k * 2016` — never
/// sliding — so a reorg cannot shift a tally across the boundary.
pub const SCIP_WINDOW_BLOCKS: Height = 2016;
/// Support threshold numerator/denominator: ≥3/4 ≥ 75% of cumulative work.
pub const SCIP_SUPPORT_NUM: u32 = 3;
pub const SCIP_SUPPORT_DEN: u32 = 4;
/// `u64` signal mask: bit 0 reserved, ids 1..=63 signalable.
pub const SCIP_MAX_ID: ScipId = 63;
/// Activation delay after the closing height on mainnet/testnet (~3 months
/// at 600 s/block). Regtest/devnet use a shorter chain-specific delay.
pub const DEFAULT_ACTIVATION_DELAY: Height = 2016;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScipStatus {
    Draft,
    Review,
    Active,
    Finalized,
}

#[derive(Debug, Clone)]
pub struct ScipDocument {
    pub scip: ScipId,
    pub title: String,
    pub status: ScipStatus,
    pub consensus_version: u32,
    pub activation_height: Option<Height>,
    pub author: String,
    pub discussions: String,
    pub created: String,
}

#[derive(Debug, Clone)]
pub struct ConsensusRules {
    pub consensus_version: u32,
    pub activations: BTreeMap<Height, u32>,
}

pub fn current_consensus_rules(height: Height, rules: &ConsensusRules) -> u32 {
    let mut active_version = rules.consensus_version;
    for (&activation_height, &new_version) in &rules.activations {
        if height >= activation_height {
            active_version = new_version;
        }
    }
    active_version
}

pub fn current_consensus_version(height: Height, activations: &BTreeMap<Height, u32>) -> u32 {
    let mut version: u32 = 1;
    for (&activation_height, &new_version) in activations {
        if height >= activation_height {
            version = new_version;
        }
    }
    version
}

/// Cumulative-work tally for one SCIP over one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowTally {
    pub support_work: U256,
    pub total_work: U256,
    pub blocks: u32,
}

/// A finalized activation decision. Once recorded it is never revoked or
/// moved (candidate invariant #35).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationRecord {
    pub scip_id: ScipId,
    pub consensus_version: u32,
    pub activation_height: Height,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GovernanceError {
    InvalidScipId(ScipId),
    DuplicateActivation(ScipId),
    NonMonotonicActivation(ScipId),
    RevocationForbidden(ScipId),
    ClosedWindowConflict(u64, ScipId),
}

impl fmt::Display for GovernanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScipId(id) => write!(f, "SCIP-{id} outside signal bit range 1..=63"),
            Self::DuplicateActivation(id) => write!(f, "SCIP-{id} already activated"),
            Self::NonMonotonicActivation(id) => {
                write!(f, "SCIP-{id} activation height/version would decrease")
            }
            Self::RevocationForbidden(id) => write!(f, "SCIP-{id} is final and cannot be revoked"),
            Self::ClosedWindowConflict(window, id) => {
                write!(f, "closed window {window} tally conflict for SCIP-{id}")
            }
        }
    }
}

impl std::error::Error for GovernanceError {}

/// Deterministic, reorg-safe activation state. `closed_windows` freezes
/// tallies once a window is complete; `activations` is sorted by
/// `(activation_height, scip_id)` and monotone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActivationRegistry {
    pub activations: Vec<ActivationRecord>,
    pub closed_windows: BTreeMap<u64, BTreeMap<ScipId, WindowTally>>,
}

fn signal_bit(scip_id: ScipId) -> u64 {
    if scip_id == 0 || scip_id > SCIP_MAX_ID {
        0
    } else {
        1u64 << scip_id
    }
}

/// Saturating U256 addition: a wrapped work sum could make a high-work
/// window look empty and silently block activation.
fn sat_add(a: U256, b: U256) -> U256 {
    if b == [0; 4] {
        return a;
    }
    let sum = u256_add(a, b);
    if u256_le(sum, a) {
        [u64::MAX; 4]
    } else {
        sum
    }
}

/// `a - b` for `a >= b` (little-endian limbs, borrow propagated).
fn sub_le(a: U256, b: U256) -> U256 {
    let mut out = [0u64; 4];
    let mut borrow = 0i128;
    for i in 0..4 {
        let diff = a[i] as i128 - b[i] as i128 - borrow;
        if diff < 0 {
            out[i] = (diff + (1i128 << 64)) as u64;
            borrow = 1;
        } else {
            out[i] = diff as u64;
            borrow = 0;
        }
    }
    out
}

fn target_work(target: &str) -> U256 {
    match hex::decode(target) {
        Ok(bytes) if bytes.len() == 32 => {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            crate::consensus::work_from_target(&arr)
        }
        _ => [0; 4],
    }
}

pub fn window_index_for(height: Height) -> u64 {
    height / SCIP_WINDOW_BLOCKS
}

pub fn window_bounds(index: u64) -> (Height, Height) {
    let start = index.saturating_mul(SCIP_WINDOW_BLOCKS);
    (
        start,
        start.saturating_add(SCIP_WINDOW_BLOCKS).saturating_sub(1),
    )
}

/// Pure tally over an arbitrary header slice. Callers supply exactly the
/// headers of one window; `blocks` counts them for completeness checks.
pub fn evaluate_window(headers: &[BlockHeader], scip_id: ScipId) -> WindowTally {
    let bit = signal_bit(scip_id);
    let mut tally = WindowTally::default();
    for header in headers {
        let work = target_work(&header.target);
        tally.total_work = sat_add(tally.total_work, work);
        if bit != 0 && header.scip_signals & bit != 0 {
            tally.support_work = sat_add(tally.support_work, work);
        }
        tally.blocks = tally.blocks.saturating_add(1);
    }
    tally
}

/// `support * 4 >= total * 3` without a 256-bit multiplication: for integer
/// values this is exactly `support >= total - floor(total / 4)`.
pub fn passes_threshold(tally: &WindowTally) -> bool {
    if tally.blocks == 0 || tally.total_work == [0; 4] {
        return false;
    }
    let quarter = u256_div(tally.total_work, u256_from_u64(4));
    let needed = sub_le(tally.total_work, quarter);
    u256_le(needed, tally.support_work)
}

/// `activation_height = (window_index + 1) * 2016 + delay` (ADR-0037).
pub fn activation_height_for(window_index: u64, delay: Height) -> Height {
    window_index
        .saturating_add(1)
        .saturating_mul(SCIP_WINDOW_BLOCKS)
        .saturating_add(delay)
}

impl ActivationRegistry {
    pub fn record_for(&self, scip_id: ScipId) -> Option<&ActivationRecord> {
        self.activations.iter().find(|r| r.scip_id == scip_id)
    }

    pub fn is_activated(&self, scip_id: ScipId, height: Height) -> bool {
        self.record_for(scip_id)
            .is_some_and(|r| height >= r.activation_height)
    }

    /// Insert an activation. Equal records are idempotent (restart replay),
    /// any differing duplicate is rejected: SCIPs are final and monotone.
    pub fn register(&mut self, record: ActivationRecord) -> Result<(), GovernanceError> {
        if signal_bit(record.scip_id) == 0 {
            return Err(GovernanceError::InvalidScipId(record.scip_id));
        }
        if let Some(existing) = self.record_for(record.scip_id) {
            if *existing == record {
                return Ok(());
            }
            if existing.activation_height != record.activation_height {
                return Err(GovernanceError::NonMonotonicActivation(record.scip_id));
            }
            return Err(GovernanceError::DuplicateActivation(record.scip_id));
        }
        if self
            .activations
            .iter()
            .any(|r| r.activation_height > record.activation_height)
        {
            return Err(GovernanceError::NonMonotonicActivation(record.scip_id));
        }
        let pos = self.activations.partition_point(|r| {
            (r.activation_height, r.scip_id) < (record.activation_height, record.scip_id)
        });
        self.activations.insert(pos, record);
        Ok(())
    }

    /// Explicit revocation is always rejected (finality, ARCHITECT §8.1).
    pub fn revoke(&mut self, scip_id: ScipId) -> Result<(), GovernanceError> {
        Err(GovernanceError::RevocationForbidden(scip_id))
    }

    /// Freeze a completed window. Recomputing the same window (e.g. after a
    /// restart) must yield the identical tally — a fork that rewrites a
    /// closed window is rejected as a conflict.
    pub fn freeze_window(
        &mut self,
        index: u64,
        tally_by_scip: BTreeMap<ScipId, WindowTally>,
    ) -> Result<(), GovernanceError> {
        if let Some(frozen) = self.closed_windows.get(&index) {
            for (id, tally) in &tally_by_scip {
                if frozen.get(id).is_some_and(|old| old != tally) {
                    return Err(GovernanceError::ClosedWindowConflict(index, *id));
                }
            }
            return Ok(());
        }
        self.closed_windows.insert(index, tally_by_scip);
        Ok(())
    }

    /// Translate finalized records to the height-keyed version map used by
    /// `current_consensus_rules`. Ties at one height resolve by max version.
    pub fn consensus_rules(&self) -> ConsensusRules {
        let mut activations = BTreeMap::new();
        for record in &self.activations {
            let entry = activations.entry(record.activation_height).or_insert(0);
            *entry = (*entry).max(record.consensus_version);
        }
        ConsensusRules {
            consensus_version: CURRENT_CONSENSUS_VERSION,
            activations,
        }
    }
}

/// Derive the full registry from a canonical header prefix plus already
/// frozen windows. `known` supplies `(scip_id, consensus_version)` pairs for
/// the SCIPs this build understands; missing ids are simply not tracked.
/// Windows with fewer than 2016 headers are open and never produce tallies.
pub fn registry_from_headers(
    headers: &[BlockHeader],
    frozen: &ActivationRegistry,
    known: &[(ScipId, u32)],
    delay: Height,
) -> Result<ActivationRegistry, GovernanceError> {
    let mut registry = ActivationRegistry {
        activations: frozen.activations.clone(),
        closed_windows: frozen.closed_windows.clone(),
    };
    let mut by_window: BTreeMap<u64, Vec<BlockHeader>> = BTreeMap::new();
    for header in headers {
        by_window
            .entry(window_index_for(header.index))
            .or_default()
            .push(header.clone());
    }
    let mut new_windows = Vec::new();
    for (index, window_headers) in by_window {
        if window_headers.len() as u64 != SCIP_WINDOW_BLOCKS {
            continue;
        }
        let mut tallies = BTreeMap::new();
        for (id, _) in known {
            let tally = evaluate_window(&window_headers, *id);
            tallies.insert(*id, tally);
        }
        registry.freeze_window(index, tallies.clone())?;
        new_windows.push((index, tallies));
    }
    for (index, tallies) in new_windows {
        for (id, version) in known {
            if tallies.get(id).is_some_and(passes_threshold) {
                registry.register(ActivationRecord {
                    scip_id: *id,
                    consensus_version: *version,
                    activation_height: activation_height_for(index, delay),
                })?;
            }
        }
    }
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_activations_returns_initial_version() {
        let rules = ConsensusRules {
            consensus_version: 1,
            activations: BTreeMap::new(),
        };
        assert_eq!(current_consensus_rules(0, &rules), 1);
        assert_eq!(current_consensus_rules(100, &rules), 1);
        assert_eq!(current_consensus_rules(u64::MAX, &rules), 1);
    }

    #[test]
    fn activation_at_height_100() {
        let mut rules = ConsensusRules {
            consensus_version: 1,
            activations: BTreeMap::new(),
        };
        rules.activations.insert(100, 2);
        assert_eq!(current_consensus_rules(0, &rules), 1);
        assert_eq!(current_consensus_rules(99, &rules), 1);
        assert_eq!(current_consensus_rules(100, &rules), 2);
        assert_eq!(current_consensus_rules(1000, &rules), 2);
    }

    #[test]
    fn multiple_activations() {
        let mut rules = ConsensusRules {
            consensus_version: 1,
            activations: BTreeMap::new(),
        };
        rules.activations.insert(100, 2);
        rules.activations.insert(200, 3);
        assert_eq!(current_consensus_rules(0, &rules), 1);
        assert_eq!(current_consensus_rules(99, &rules), 1);
        assert_eq!(current_consensus_rules(100, &rules), 2);
        assert_eq!(current_consensus_rules(199, &rules), 2);
        assert_eq!(current_consensus_rules(200, &rules), 3);
        assert_eq!(current_consensus_rules(500, &rules), 3);
    }

    #[test]
    fn activation_boundary_exact_height() {
        let mut rules = ConsensusRules {
            consensus_version: 1,
            activations: BTreeMap::new(),
        };
        rules.activations.insert(50, 2);
        assert_eq!(current_consensus_rules(49, &rules), 1);
        assert_eq!(current_consensus_rules(50, &rules), 2);
    }

    #[test]
    fn current_consensus_version_standalone() {
        let mut activations = BTreeMap::new();
        activations.insert(100, 2);
        activations.insert(200, 3);
        assert_eq!(current_consensus_version(0, &activations), 1);
        assert_eq!(current_consensus_version(100, &activations), 2);
        assert_eq!(current_consensus_version(200, &activations), 3);
    }

    fn window_headers(signaled: usize) -> Vec<BlockHeader> {
        (0..SCIP_WINDOW_BLOCKS)
            .map(|i| BlockHeader {
                index: i,
                timestamp: i * 600,
                previous_hash: "00".repeat(32),
                hash: String::new(),
                nonce: 0,
                target: hex::encode([0x0f; 32]),
                consensus_version: 1,
                state_root: [0; 32],
                tx_root: [0; 32],
                receipts_root: [0; 32],
                scip_signals: if (i as usize) < signaled {
                    signal_bit(3)
                } else {
                    0
                },
                base_fee_per_gas: 0,
            })
            .collect()
    }

    #[test]
    fn work_weighted_threshold_boundary() {
        let pass = evaluate_window(&window_headers(1512), 3);
        assert_eq!(pass.blocks, 2016);
        assert!(passes_threshold(&pass));
        let fail = evaluate_window(&window_headers(1511), 3);
        assert!(!passes_threshold(&fail));
        for other_id in [1, 2, 4, 63] {
            assert!(!passes_threshold(&evaluate_window(
                &window_headers(2016),
                other_id
            )));
        }
    }

    #[test]
    fn empty_window_never_activates() {
        assert!(!passes_threshold(&WindowTally::default()));
        assert!(!passes_threshold(&evaluate_window(&[], 3)));
    }

    #[test]
    fn activation_height_is_close_plus_delay() {
        assert_eq!(activation_height_for(0, DEFAULT_ACTIVATION_DELAY), 4032);
        assert_eq!(activation_height_for(1, 4), 4036);
        assert_eq!(window_bounds(0), (0, 2015));
        assert_eq!(window_index_for(2015), 0);
        assert_eq!(window_index_for(2016), 1);
    }

    #[test]
    fn registry_is_monotone_and_final() {
        let mut registry = ActivationRegistry::default();
        let record = ActivationRecord {
            scip_id: 3,
            consensus_version: 2,
            activation_height: 4032,
        };
        registry.register(record).unwrap();
        registry.register(record).unwrap();
        assert_eq!(
            registry.register(ActivationRecord {
                activation_height: 5000,
                ..record
            }),
            Err(GovernanceError::NonMonotonicActivation(3))
        );
        assert_eq!(
            registry.register(ActivationRecord {
                consensus_version: 9,
                ..record
            }),
            Err(GovernanceError::DuplicateActivation(3))
        );
        assert_eq!(
            registry.revoke(3),
            Err(GovernanceError::RevocationForbidden(3))
        );
        assert_eq!(
            registry.register(ActivationRecord {
                scip_id: 0,
                ..record
            }),
            Err(GovernanceError::InvalidScipId(0))
        );
        assert_eq!(registry.consensus_rules().activations.get(&4032), Some(&2));
    }

    #[test]
    fn frozen_window_conflict_is_rejected() {
        let mut registry = ActivationRegistry::default();
        let tally = evaluate_window(&window_headers(2016), 3);
        let mut tallies = BTreeMap::new();
        tallies.insert(3, tally);
        registry.freeze_window(0, tallies.clone()).unwrap();
        registry.freeze_window(0, tallies).unwrap();
        let mut other = BTreeMap::new();
        other.insert(3, evaluate_window(&window_headers(1512), 3));
        assert_eq!(
            registry.freeze_window(0, other),
            Err(GovernanceError::ClosedWindowConflict(0, 3))
        );
    }

    #[test]
    fn registry_from_headers_activates_only_complete_windows() {
        let known = [(3u32, 2u32)];
        let partial = registry_from_headers(
            &window_headers(1512)[..100],
            &ActivationRegistry::default(),
            &known,
            4,
        )
        .unwrap();
        assert!(partial.activations.is_empty());
        assert!(partial.closed_windows.is_empty());

        let full = registry_from_headers(
            &window_headers(1512),
            &ActivationRegistry::default(),
            &known,
            4,
        )
        .unwrap();
        assert_eq!(full.activations.len(), 1);
        assert_eq!(full.activations[0].activation_height, 2020);
        assert_eq!(full.closed_windows.len(), 1);

        let replay = registry_from_headers(&window_headers(1512), &full, &known, 4).unwrap();
        assert_eq!(replay, full);
    }
}
