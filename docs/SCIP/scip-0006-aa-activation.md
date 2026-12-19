---
scip: 6
title: Account Abstraction (UserOperation + EntryPoint) activation
status: Draft
consensus_version: 5 (pre-mainnet allocation in STAGE5_SCIP_VERSIONS; SCIP activation registry is authoritative)
activation_height: TBD (signaled via the S5-core-P01 mechanism; regtest/devnet override via `sc devnet scip activate 6 --at <height>`)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
updated: 2026-12-19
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
2. `EntryPoint`: **precompile `0x08`** (ADR-0041 decision). Native dispatch
   gives deterministic gas and a small audit surface; a system contract was
   rejected because it adds storage-root churn to every validation path. The
   dispatch is a consensus change gated by `activation_height`
   (`consensus_version >= 5`).
3. Validation: delegated signature check via `staticcall` to the account
   contract, gas bounded by `VALIDATE_USER_OP_GAS_LIMIT` (anti-DoS), paymaster
   deposit ≥ declared gas limit (solvency before inclusion, candidate invariant
   #33), separate mempool with its own caps (candidate invariant #32).
4. Bundler is opt-in (`[aa] bundler_enabled`, default off, config.toml +
   restart); batch semantics of `agent_signAndSubmitBatch` remain intact.
5. `sc_getValidatorSet` and sponsor RPC surfaces report honest live state;
   staking types (S5-core-P07) activate through the dedicated SCIP-0007
   (`consensus_version >= 6`), not through this AA packet — ADR-0042 decision.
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

`crates/strangecoin-core/src/aa` (UserOperation codec),
`crates/strangecoin-core/src/mempool` (`MempoolTrait` + UserOp rules),
`crates/strangecoin-vm-wasm/src/precompiles/entry_point.rs` (`0x08`),
`UserOperationMempool`, bundler, ADR-0041, ADR-0032 (paymaster),
`S5-core-P05` / `S5-core-P06`.

## Implementation notes (S5-core-P05)

- `USER_OP_FORMAT_VERSION = 1` is an independent codec version; the shared
  `FORMAT_VERSION` (currently 10 after ADR-0040) and genesis hashes do **not**
  change. `user_op_hash = blake3(canonical user op bytes)` is a separate
  namespace from `txid`; a bundled UserOp is carried by an ordinary
  `Transaction::Call` to `0x08`.
- SCIP-6 is allocated consensus version 5 by `STAGE5_SCIP_VERSIONS` in
  `src/governance/mod.rs`. Activation flows through the S5-core-P01 registry;
  `consensus_version >= 5` gates `0x08` dispatch, UserOp admission and bundling.
  Ordering (`validate_version_order`) requires SCIP-4 (version 3) and SCIP-5
  (version 4) to activate before version 5.
- Bundler is off by default (`[aa] bundler_enabled = false`); enabling is a
  config.toml + restart operation, never a live toggle.
- Paymaster sponsorship is a separate `S5-core-P06` / ADR-0032 step on the same
  SCIP-6-gated path: on-chain deposits, a sponsor policy hook and same-block
  `postOp` accounting, with V-48/V-64 quota + rate-limit + floor mitigations.
  Bundler reputation is local and height-based with no slashing (V-62 residual).
