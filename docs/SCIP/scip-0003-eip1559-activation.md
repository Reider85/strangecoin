---
scip: 3
title: EIP-1559 dynamic base fee activation
status: Draft
consensus_version: TBD (allocated by SCIP activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
---

# SCIP-0003: EIP-1559 dynamic base fee activation

## Abstract

Replace the fixed `FEE_SC_PER_GAS = 0` regime with an EIP-1559-style base fee:
`base_fee_per_gas` is a header field adjusted each block by
`gas_used / block_gas_limit` (50% target, ±1/8 max change per block,
fixed-point U256 arithmetic), the paid fee decomposes into burned and miner
parts, and transaction fee fields become `max_fee_per_gas` +
`max_priority_fee_per_gas`. This SCIP only reserves the activation slot; the
protocol work lands in `S5-core-P03`.

## Motivation

- Fixed fees give no congestion signal and no burn: the security budget and
  fee discovery are both absent (ARCHITECT §7.2).
- `agent_estimateTaskCost` is pinned to a hardcoded constant (AI-P06 honesty
  gap); a real base fee makes fee estimates a pure function of chain state.
- Invariant #20 (`fee_burned + fee_to_miner = total_fees`) cannot be enforced
  until the fee split exists.

## Specification

1. `BlockHeader` gains `base_fee_per_gas` (u64 BE) in a separate format bump
   from SCIP-0002 signaling field; the bump is part of `S5-core-P03`.
2. `next_base_fee(parent, gas_used) = parent ± max(1, parent/8)` with target
   50% of `BLOCK_GAS_LIMIT`, clamped by a fixed floor; all arithmetic in
   u128/U256, no floats.
3. `decompose_fee(total_fees) -> (burned, miner)`; burn reduces total supply
   in state (no null-address shortcut), miner gets the tip.
4. Tx fee fields: `max_fee_per_gas` + `maxPriorityFeePerGas`; mempool priority
   by effective gas price, RBF by tip, fee-floor on insert.
5. Activation through the registry from `S5-core-P01` at `activation_height`.
   Before that height the fixed-fee rules remain in force.
6. Parameter values (floor, gas target, block gas limit) are pre-mainnet
   genesis constants; after mainnet freeze any change needs a new SCIP.

## Rationale

The ±1/8 bound and 50% target are the EIP-1559 constants: a single block
cannot swing the fee by more than 12.5%, so estimation from recent headers is
stable and deterministic. Work-weighted SCIP signaling prevents a low-work
miner from forcing early activation.

## Backward Compatibility

Hard fork with `consensus_version` bump. Nodes running the old version accept
blocks up to the activation height and reject them afterwards. Pre-mainnet
breaking: header/tx changes enter Changelog 5.0.0 by `S5-VER-P02`.

## Reference Implementation

`crates/strangecoin-core/src/economics/fee_market.rs` (pure functions),
`src/blockchain/block_executor.rs` (consensus enforcement),
`crates/strangecoin-api/src/eth.rs` (`eth_feeHistory`, `eth_gasPrice`),
`S5-core-P03`.
