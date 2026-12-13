//! Governance-фасад P02: re-export SCIP-реализации из core (S1-P05).
//! Реальный код: `crates/strangecoin-core/src/governance/scip.rs`
//! (SCIP-документы, `ConsensusRules`, activation height; процесс — `docs/SCIP/`).
//! Не заглушка: monolith-потребители получают типы через этот re-export
//! (BUG-S0-020; см. также BUG-S0-006).
pub use strangecoin_core::governance::*;

use strangecoin_core::consensus::is_regtest;
use strangecoin_core::types::Block;

/// Pre-mainnet consensus-version allocations for the Stage 5 SCIPs tracked
/// by the on-chain registry (ADR-0037). Each consuming prompt may refine its
/// own version; the mapping is deterministic and source-controlled.
pub const STAGE5_SCIP_VERSIONS: &[(ScipId, u32)] = &[(3, 2), (4, 3), (5, 4), (6, 5)];

/// Regtest/devnet use a short activation delay so signaling e2e tests do not
/// need thousands of blocks; mainnet/testnet keep the ~3-month delay.
pub fn activation_delay_for_chain(chain_id: u32) -> Height {
    if is_regtest(chain_id) {
        4
    } else {
        DEFAULT_ACTIVATION_DELAY
    }
}

/// Advance a registry with every now-complete window of a canonical chain.
/// Windows below `chain_base` (partial chains from snapshot import) are not
/// recomputed — their frozen tallies come from the `meta` CF, never from a
/// missing local prefix.
pub fn advance_registry(
    registry: &mut ActivationRegistry,
    chain: &[Block],
    chain_id: u32,
) -> Result<Vec<ActivationRecord>, GovernanceError> {
    let before: Vec<_> = registry.activations.clone();
    // All windows present in the chain are checked, including frozen ones:
    // a fork that rewrites a closed window must be detected at adoption,
    // not silently skipped. `freeze_window` compares and rejects conflicts.
    let headers: Vec<_> = chain.iter().map(Block::header).collect();
    let delay = activation_delay_for_chain(chain_id);
    *registry = registry_from_headers(&headers, registry, STAGE5_SCIP_VERSIONS, delay)?;
    Ok(registry
        .activations
        .iter()
        .filter(|r| !before.contains(r))
        .copied()
        .collect())
}

/// Full restart recovery: persisted registry is authoritative for closed
/// windows; anything the chain can still prove is re-derived deterministically.
pub fn registry_for_chain(
    chain: &[Block],
    persisted: &ActivationRegistry,
    chain_id: u32,
) -> Result<ActivationRegistry, GovernanceError> {
    let mut registry = persisted.clone();
    advance_registry(&mut registry, chain, chain_id)?;
    Ok(registry)
}
