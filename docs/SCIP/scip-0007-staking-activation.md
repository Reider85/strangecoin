---
scip: 7
title: Validator deposit (staking infrastructure placeholder) activation
status: Draft
consensus_version: 6 (pre-mainnet allocation in STAGE5_SCIP_VERSIONS; SCIP activation registry is authoritative)
activation_height: TBD (signaled via the S5-core-P01 mechanism; regtest/devnet override via `sc devnet scip activate 7 --at <height>`)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-19
---

# SCIP-0007: Staking infrastructure activation

> **Numbering note (ADR-0037 FBP):** slot 0002 is occupied by state-root
> enforcement and SCIP-0006 is reserved for account abstraction. Staking types
> therefore use SCIP-0007; ADR-0042 records the allocation before code.

## Abstract

Register the activation slot for `ValidatorDeposit`, a consensus bookkeeping
transaction that records a validator deposit in the existing state root. This
SCIP defines a Stage 7 *infrastructure placeholder*: no PoS phase, no rewards,
no slashing, no lock-up. Implementation lands in `S5-core-P07`.

## Motivation

- Stage 5 must leave typed `ValidatorSet` / deposit / withdrawal / slashing
  building blocks for Stage 7 without activating Casper FFG, BLS or staking
  rewards (ROADMAP "Staking infrastructure placeholder", ARCHITECT §7.5).
- `sc_getValidatorSet` is currently an honest PoW-only stub; operators need a
  real, chain-derived deposit list with an explicit `pos_active: false`.
- A new canonical transaction variant is a consensus rule change (invariant
  #21), so it needs its own activation height derived from the P01 registry.

## Specification

1. `Transaction::ValidatorDeposit { validator, amount }` with canonical tag 5;
   `FORMAT_VERSION` moves 10 → 11 and all golden vectors / genesis hashes are
   regenerated in the same code commit (pre-mainnet breaking change).
2. Activation via the P01 registry, entry `(7, 6)` in `STAGE5_SCIP_VERSIONS`
   (`consensus_version >= 6`). Before the activation height the transaction
   type is unknown and rejected, both at block validation and at admission.
3. Deposit state is a domain-separated account `stake/<validator>` inside
   `State.balances`; the existing SMT state root commits to it (invariant #19).
   Deposits and the pure-core withdrawal function conserve total supply;
   ordinary transfers to/from `stake/…` are rejected.
4. Genesis constants: min stake 1000 SC, max 5% of supply, with fail-closed
   validation; no new header field.
5. `sc_getValidatorSet` reports real deposits with `pos_active: false` and
   `sc_getDeposit {addr}` reports a single recorded deposit; both are pure
   chain-derived responses with no clock or RNG.
6. Deferred (Stage 7, not activated here): validator set rotation, rewards,
   slashing, withdrawal lock-up, Casper FFG finality, BLS12-381 aggregation.

## Rationale

The dedicated SCIP keeps the shared-format change independent of SCIP-6 (AA)
and SCIP-3 (fee market). Committing the ledger through the existing SMT avoids a
new root field and a witness-version bump, which would be disproportionate for
a skeleton. Free withdrawal at the pure-core level is honest about the fact
that no consensus lock exists yet.

## Backward Compatibility

Hard fork: existing transaction variants keep their canonical bytes except for
the shared version byte (regenerated genesis hashes); nodes must upgrade in
sync. Pre-mainnet only — no migration path is required.

## Reference Implementation

`S5-core-P07`: `crates/strangecoin-core/src/economics/staking.rs`,
`types.rs`/`serialize.rs` (tag 5, `FORMAT_VERSION = 11`), `state/inner.rs`,
`src/governance/mod.rs` (`(7, 6)`), `src/blockchain/rpc_backend.rs`,
`crates/strangecoin-api/src/sc.rs`, `tests/staking.rs`.

## Implementation notes (S5-core-P07)

- `SlashingCondition` is defined but no slashing rule is active.
- On-chain withdrawal is explicitly deferred to Stage 7 (FBP in ADR-0042).
- Devnet override is `sc devnet scip activate 7 --at <height>` (regtest only).
