---
scip: 3
title: EIP-1559 dynamic base fee activation
status: Draft
consensus_version: 2 (pre-mainnet allocation in STAGE5_SCIP_VERSIONS; final allocation by activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism; regtest/devnet override at small heights)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
updated: 2026-12-14 (S5-core-P03 / ADR-0039 design decisions)
---

# SCIP-0003: EIP-1559 dynamic base fee activation

## Abstract

Replace the fixed `FEE_SC_PER_GAS = 0` regime with an EIP-1559-style base fee:
`base_fee_per_gas` is a header field adjusted each block by
`gas_used / block_gas_limit` (50% target, ±1/8 max change per block,
fixed-point u128 arithmetic), the paid fee decomposes into burned and miner
parts, and transaction fee fields become `max_fee_per_gas` +
`max_priority_fee_per_gas`. Activation is through the S5-core-P01 registry at
`consensus_version >= 2`; before activation the zero-fee regime remains.
Design decisions are frozen in ADR-0039; the protocol work lands in
`S5-core-P03`.

## Motivation

- Fixed fees give no congestion signal and no burn: the security budget and
  fee discovery are both absent (ARCHITECT §7.2).
- `agent_estimateTaskCost` is pinned to a hardcoded constant (AI-P06 honesty
  gap); a real base fee makes fee estimates a pure function of chain state.
- Invariant #20 (`fee_burned + fee_to_miner = total_fees`) cannot be enforced
  until the fee split exists.

## Specification

1. `BlockHeader` / `Block` gain `base_fee_per_gas` (u64 BE, after
   `scip_signals`); `FORMAT_VERSION` 8 → 9, `HEADER_WIRE_LEN` 229 → 237.
   Genesis hashes are regenerated on the bump.
2. `next_base_fee(parent, parent_gas_used, gas_limit, floor) = parent ±
   max(1, parent/8) × |gas_used − target| / target` with `target =
   gas_limit / 2`, clamped to `[floor, u64::MAX]`; all intermediates u128,
   no floats. Parent `gas_used` is summed from the parent `State`'s receipts
   (replay the parent when receipts are unavailable, otherwise fail closed)
   — it is deliberately not a header field (ADR-0039 §3).
3. `decompose_fee(total_fees, base_fee, gas_used) -> (burned, miner)` with
   `burned = min(total_fees, base_fee × gas_used)` and
   `miner = total_fees − burned`: `burned + miner = total_fees` structurally
   (invariant #20). Burn reduces total supply in state (no null-address
   shortcut), miner gets the tip as a separate credit from the coinbase
   reward. Transfers consume the fixed `TRANSFER_GAS_COST = 21_000`.
4. Tx fee fields **replace** `fee`: `max_fee_per_gas` +
   `max_priority_fee_per_gas`; `effective_price = min(max_fee, base_fee +
   max_priority)`. Mempool priority by effective price (txid tie-break), RBF
   by tip (≥30% bump), fee-floor on insert.
5. Activation through the registry from `S5-core-P01` at `activation_height`
   (`consensus_version >= 2`). Before that height the fixed-fee rules remain
   in force.
6. Parameter values (`base_fee_per_gas_initial`, `base_fee_floor`, gas target,
   block gas limit) are pre-mainnet genesis constants; after mainnet freeze
   any change needs a new SCIP. RPC: `eth_gasPrice`, `eth_feeHistory`,
   `eth_maxPriorityFeePerGas`; `agent_estimateTaskCost` / MCP `estimate_fee`
   quote real VM gas × current base + tip (`FEE_SC_PER_GAS` removed).

## Rationale

The ±1/8 bound and 50% target are the EIP-1559 constants: a single block
cannot swing the fee by more than 12.5%, so estimation from recent headers is
stable and deterministic. Work-weighted SCIP signaling prevents a low-work
miner from forcing early activation.

## Backward Compatibility

Hard fork with `consensus_version` bump (`FORMAT_VERSION` 8 → 9 at the wire
level from the start; zero-fee semantics until activation). Nodes running the
old version reject the new wire format. Pre-mainnet breaking: header and tx
fee-field changes are listed in the Changelog 5.0.0 Unreleased section opened
by `S5-core-P03` and finalized by `S5-VER-P02`.

## Reference Implementation

`crates/strangecoin-core/src/economics/fee_market.rs` (pure functions),
`src/blockchain/block_executor.rs` (consensus enforcement),
`crates/strangecoin-api/src/eth.rs` (`eth_feeHistory`, `eth_gasPrice`),
`S5-core-P03`.
