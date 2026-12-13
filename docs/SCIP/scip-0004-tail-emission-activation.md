---
scip: 4
title: Tail emission activation
status: Draft
consensus_version: TBD (allocated by SCIP activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
---

# SCIP-0004: Tail emission activation

## Abstract

Enable the tail-emission branch of `block_reward_at_height(h, total_supply) =
max(base_reward, tail_rate × total_supply)` through the SCIP activation path,
so that the security budget does not collapse to zero after the initial
emission schedule (ARCHITECT §7.1). The formula exists since Stage 0; this
SCIP defines the activation gate and the fixed-point parameters. Implementation
lands in `S5-core-P02`.

## Motivation

- A finite emission schedule eventually pays only fees; with a non-existent
  fee market (SCIP-0003) that means an unsecured chain.
- A constant tail provides a predictable security budget independent of
  demand.

## Specification

1. Activation is an explicit `TAIL_EMISSION_ACTIVATION_HEIGHT` allocated by
   the `S5-core-P01` registry. The previously considered alternative —
   auto-trigger at `total_supply ≥ max_supply_pre_tail` — is rejected because
   supply depends on chain history and could not be predicted by a
   deterministic height-gate in validation; an explicit height is auditable.
2. `tail_rate = 0.6% / year` (Monero value), represented as
   `tail_rate_num / tail_rate_den` with u128 intermediate arithmetic (no
   floats). Reward before activation: `base_reward`. After: the `max(...)`
   formula.
3. Genesis fields: `max_supply_pre_tail`, `tail_rate_num`, `tail_rate_den`,
   `TAIL_EMISSION_ACTIVATION_HEIGHT` (TBD for mainnet until freeze; small for
   devnet/regtest).
4. `TailEmissionActivated` is an EventBus event at the activation height only;
   `block_executor` takes the reward from the active branch.
5. `sc_getEmissionInfo` reports phase and a deterministic reward forecast.
6. Invariant #6 (reward above the formula → reject) is enforced before and
   after activation.

## Rationale

Explicit height activation gives all nodes an identical, header-derived
switch point and integrates with the same monotonic registry as every other
Stage 5 consensus change. `max(base, tail × supply)` is continuous at the
transition because tail remains below the base reward until supply reaches
`max_supply_pre_tail`.

## Backward Compatibility

Hard fork at the activation height. Pre-activation nodes follow the fixed
base-reward rule; post-activation they must apply the tail formula. No
retroactive block or supply rewrite.

## Reference Implementation

`crates/strangecoin-core/src/economics/emission.rs` (pure gate),
`genesis.json` fields, `src/blockchain/block_executor.rs`, `S5-core-P02`.
