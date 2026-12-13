---
scip: 6
title: Account Abstraction (UserOperation + EntryPoint) activation
status: Draft
consensus_version: TBD (allocated by SCIP activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
---

# SCIP-0006: Account Abstraction activation

> **Numbering note (ADR-0037 FBP):** the Stage 5 plan reserved slot 0002 for
> AA, but `scip-0002-state-root-enforcement.md` already occupies it. AA is
> therefore SCIP-0006; the historical document keeps its number.

## Abstract

Introduce protocol-level account abstraction: a separate `UserOperation`
mempool, an `EntryPoint` precompile (candidate `0x08`), a bundler role,
session keys, social recovery and paymaster-sponsored gas (ADR-0032). This
SCIP reserves the activation slot and fixes the format; implementation lands
in `S5-core-P05` / `S5-core-P06`.

## Motivation

- Stage 4 only offers batched transactions through a WASM contract: one
  signature, N calls, but no per-operation validation, gas sponsorship or
  recovery policy.
- Agent identities are wallet identities (ADR-0028); fine-grained session
  keys and sponsored gas are prerequisites for agent economy.

## Specification

1. `UserOperation` fields: `sender`, `nonce`, `initCode/create`, `callData`,
   `gasLimits {validation, execution}`, `maxFeePerGas`,
   `maxPriorityFeePerGas` (aligned with SCIP-0003), `paymasterAndData`,
   `signature`; canonical serialization with its own `format_version`.
2. `EntryPoint`: precompile `0x08` vs system contract — decision fixed by gas
   determinism and audit surface in ADR-0041; either way its dispatch is a
   consensus change gated by `activation_height`.
3. Validation: delegated signature check via `staticcall` to the account
   contract, bounded gas for `validateUserOp` (anti-DoS), paymaster deposit ≥
   gas limit (solvency before inclusion), separate mempool with its own caps.
4. Bundler is opt-in (`[aa] bundler_enabled`, default off); batch semantics of
   `agent_signAndSubmitBatch` remain intact.
5. `sc_getValidatorSet` and sponsor RPC surfaces report honest live state;
   staking types (S5-core-P07) activate through SCIP-0002 if that slot is
   reassigned, otherwise through a dedicated SCIP (decided in ADR-0042).
6. Activation via the `S5-core-P01` registry; before the height, UserOps and
   EntryPoint dispatch are rejected as unknown.

## Rationale

An EntryPoint at a fixed precompile address gives deterministic gas accounting
and a small audit surface; a system contract would add storage-root churn to
every validation path. Bounded validation gas is mandatory: an attacker-
controlled account must not be able to spend unbounded block gas during
`validateUserOp`.

## Backward Compatibility

Hard fork: EOA transactions keep their existing semantics; new UserOp rules
only apply after activation. Existing batch contract path is not removed.

## Reference Implementation

`crates/strangecoin-core/src/abi`/`vm` (EntryPoint dispatch),
`UserOperationMempool`, bundler, ADR-0041, ADR-0032 (paymaster),
`S5-core-P05` / `S5-core-P06`.
