# ADR-0039: EIP-1559 dynamic base fee market

## Status

Accepted (2026-12-14) — `S5-core-P03` (`analytics/prompt-stage5.md` §S5-core-P03).
This ADR and the SCIP-0003 update are committed **before** the code commit per
the Stage 5 amendment-first gate (§3 #2, BF-S4-P09). ADR-0037 (on-chain
signaling + activation registry) and ADR-0038 (tail emission activation) are
hard prerequisites: SCIP-3 activation is allocated by the P01 registry, never
by an out-of-band flag.

## Context

`crates/strangecoin-core/src/economics/fee_market.rs` is a stub exporting
`FEE_SC_PER_GAS = 0`, shared by the MCP `estimate_fee` tool and the agent
JSON-RPC `agent_estimateTaskCost`. Fees are inert in the state transition:
every transaction variant carries `fee: u64` (part of the signed preimage and
txid) but `state::inner` never debits or credits it. The mempool and UI only
*reserve* `value + fee` when checking balances.

Facts that constrain the design:

- `gas_used` exists only in `Receipt` (committed through `receipts_root` in the
  header), **not** in `BlockHeader`. The prompt's shorthand «gas_used уже
  есть» refers to receipts.
- `FORMAT_VERSION = 8` after ADR-0037 added `scip_signals`; `HEADER_WIRE_LEN =
  229`. Genesis hashes are pinned in `consensus.rs` and must be regenerated.
- `STAGE5_SCIP_VERSIONS` already allocates SCIP-3 → `consensus_version = 2`;
  `validate_version_order` enforces monotone activation.
- Invariant #20 (`fee_burned + fee_to_miner = total_fees`) is documented as
  degenerate (`0 + 0 = 0`) and cannot be enforced until a split exists.

## Decision

### 1. Activation source and gate (same pattern as ADR-0038 §2)

Activation is the explicit height allocated by the P01 registry for SCIP-3.
The chain decides it through the 2016-block signaling window with the ≥75%
cumulative-work threshold; regtest/devnet may use the P01 override
(`force_scip_activation(3, H)`, `chain_id == 3` only) at small heights.
Mainnet/testnet allocation is TBD until the mainnet freeze.

- **Core (pure):** `fee_active = block.consensus_version >=
  FEE_MARKET_CONSENSUS_VERSION (= 2)`; no registry access, no I/O.
- **Node (authoritative):** mining and fee quoting use
  `ConsensusManager::expected_version(height) >= 2`.
- Before activation the zero-fee regime remains: the new fields are encoded
  but no fee is charged and no base-fee constraint is enforced. This keeps
  every pre-activation golden vector semantically valid even though the wire
  format changed (see §2).

`>= 2` is a max-version predicate; equivalence with the per-SCIP predicate
holds only while Stage 5 versions activate in allocation order
(`validate_version_order`). This is the accepted ADR-0038 trade-off.

### 2. Wire format (breaking, pre-mainnet)

- `BlockHeader` / `Block` gain `base_fee_per_gas: u64`, appended after
  `scip_signals` as 8 BE bytes. `FORMAT_VERSION 8 → 9`,
  `HEADER_WIRE_LEN 229 → 237`. `header()` / `from_header()` mirror the field.
- The three transaction variants replace the single `fee: u64` with
  `max_fee_per_gas: u64` and `max_priority_fee_per_gas: u64` (both BE u64 in
  the canonical order where `fee` used to be, priority second). This matches
  SCIP-0003 «fee fields become …» and removes `FEE_SC_PER_GAS` cleanly.
- `genesis.json` / `genesis-testnet.json` gain `base_fee_per_gas_initial` and
  `base_fee_floor` (integer atomic units, no floats). The genesis header
  carries the initial base fee, so both pinned genesis hashes are regenerated
  via `cargo run --example print_genesis_hashes`.
- Changelog 5.0.0 (Unreleased section opened in the code commit, finalized by
  S5-VER-P02) lists the header and transaction fee-field break explicitly.

### 3. Base fee formula and parent gas source

- `next_base_fee(parent, parent_gas_used, gas_limit, floor) = parent ±
  max(1, parent/8) × |gas_used − target| / target`, where `target =
  gas_limit / 2` (EIP-1559 constants: 50% target, ±1/8 maximum change per
  block), clamped to `[floor, u64::MAX]`. All intermediates are `u128`; no
  floats, no RNG, no wall clock.
- **FBP (parent gas source):** `gas_used` is not a header field. The node
  derives it from the parent `State`'s receipts (`sum(receipt.gas_used)`),
  which are recomputed deterministically by `apply_*`. This avoids a second
  header field and keeps light-client verification working through the
  existing `receipts_root` commitment. The input must survive restart and
  snapshot import: replay the parent when receipts are unavailable, and
  fail-closed with an explicit error if no receipt source exists.
- Rejected alternative: add `gas_used` to the header (self-contained but a
  larger breaking surface and another genesis regeneration for no consensus
  gain). Also rejected: a node-only `meta` CF gas index (SPV cannot verify).
- Transfers have no `gas_limit` field; they consume the fixed
  `TRANSFER_GAS_COST = 21_000` gas, reported in their receipt, counted by the
  block gas guard, and used in base-fee demand. This makes transfer-only
  traffic move the base fee and keeps fee semantics consistent with calls.

### 4. Fee split, invariant #20 and state accounting

- `effective_price(tx, base_fee) = min(max_fee_per_gas, base_fee +
  max_priority_fee_per_gas)`; `validate_tx_fee_fields` rejects
  `max_priority_fee_per_gas > max_fee_per_gas` and `max_fee_per_gas <
  base_fee` while active.
- `decompose_fee(total_fees, base_fee, gas_used) -> (burned, miner)` with
  `burned = min(total_fees, base_fee × gas_used)` and `miner = total_fees −
  burned`. Thus `burned + miner = total_fees` **by construction** — invariant
  #20 becomes structurally enforced, not merely asserted.
- `apply_non_genesis` reserves `max_fee_per_gas × gas_limit` up front, then
  charges `burned` (debit sender, credit nobody — total supply drops through
  `State::total_supply()`) and `miner` (debit sender, credit the coinbase
  recipient) per non-coinbase transaction, refunding the unused reservation.
  `unapply_non_genesis` reverses both legs symmetrically for reorg safety.
- The coinbase reward cap (ADR-0038 / invariant #6) stays independent: the
  miner tip is a separate credit, never folded into `coinbase.amount`.
- `validate_block_fees` in the pure core checks that the block header carries
  exactly `next_base_fee(parent…)` and that all fee fields are internally
  valid; the burn/tip split itself is verified through the hash-committed
  `state_root` after `apply_*`. A tampered header base fee or fee field is
  therefore rejected in consensus (candidate invariant #31, S5-VER-P01).

### 5. Mempool and RPC

- Mempool ordering: effective gas price descending, txid ascending as a
  deterministic tie-break (replaces randomized `HashMap::values()` order).
  RBF requires a ≥30% tip bump (`RBF_MIN_DELTA_BPS` reused), eviction is by
  lowest effective price, and insert rejects `max_fee_per_gas < base_fee`
  (the old `min_relay_fee` idea becomes a base-fee floor).
- RPC: `eth_gasPrice` = base fee + suggested tip; `eth_feeHistory` returns
  deterministic nearest-rank percentiles over the last N blocks with
  `baseFeePerGas` / `gasUsedRatio` arrays; `eth_maxPriorityFeePerGas` uses the
  same fixed window. All are pure functions of chain state (no clock/RNG).
- Honesty closeout (AI-P06): `agent_estimateTaskCost` and MCP `estimate_fee`
  use a real VM dry-run × current base + tip; `FEE_SC_PER_GAS` and the
  `fees_fixed_until_stage5` marker are removed.

### 6. Devnet parameters

Regtest genesis uses small base-fee/floor values so fee motion is observable
in short runs; the deterministic `timestamp = height × 1s` and instant-mining
policy are unchanged. No fee parameter is a wall-clock or RNG value.

## Consequences

### Positive

- The fee market is a pure function of chain state; fee estimates are
  deterministic and the fixed-price stub disappears.
- Burn reduces supply honestly (no null-address shortcut), so invariant #20
  is structurally true and Stage 5 fee UX/agent tools have real data.
- One format bump covers both the header and transaction changes.

### Negative

- Hard fork at the SCIP-3 activation height; pre-mainnet breakage is accepted
  and recorded in Changelog 5.0.0 (S5-VER-P02 finalizes).
- The max-version gate relies on monotone Stage 5 activation ordering.
- Snapshot imports without a replayable parent have no receipt source; the
  node must replay or fail closed rather than fabricate a parent gas value.
- All tx fixtures/constructors change (pre-mainnet churn).

### Neutral

- The zero-fee regime before activation is preserved as a deliberate
  compatibility window, not a stub.
- No new cryptography or dependency: fixed-point `u128` only.

## Alternatives

- **`gas_used` in the header** — rejected (larger fork, no semantic gain for
  the receipt-committed verification path).
- **Keep `fee` as a deprecated alias** — rejected (ambiguous semantics and a
  silent divergence between quoted and charged fees).
- **Null-address burn credit** — rejected (anti-goal; supply accounting must
  be a pure deduction).
- **Multidimensional fees (EIP-7706)** — Stage 6+ research, out of scope.

## Related

- ADR-0037 (SCIP signaling + registry), ADR-0038 (tail emission gate),
  SCIP-0003 (EIP-1559 activation), SCIP-0004
- `analytics/ARCHITECT.md` §7.2 (fee market), §5 (invariants #6/#20/#21),
  §8 (SCIP process)
- `crates/strangecoin-core/src/economics/fee_market.rs`,
  `crates/strangecoin-core/src/state/inner.rs`,
  `src/blockchain/block_executor.rs`, `src/mempool/`
- `analytics/prompt-stage5.md` §S5-core-P03 (КГ + artifacts), §3 gate 2
