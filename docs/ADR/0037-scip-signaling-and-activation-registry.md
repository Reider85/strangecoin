# ADR-0037: SCIP on-chain signaling + activation registry

## Status

Accepted (2026-12-13) — `S5-core-P01` (`analytics/prompt-stage5.md` §S5-core-P01).
This ADR is the hard gate for the consensus track: no Stage 5 consensus prompt
(S5-core-P02..P05, P07) may land before this decision and its SCIP drafts exist
as a **separate commit preceding the code commit** (Stage 5 gate §3 #2,
BF-S4-P09 process debt from `analytics/retro-stage4.md` §5). The number 0037 is
the next free slot: 0032 (paymaster), 0033 (mobile UI), 0034 (relayed ACP) and
0035 (ZK-ACP) are reserved in `analytics/BACKLOG.md` §5, 0036 is the web stack.

## Context

`crates/strangecoin-core/src/governance/scip.rs` (Stage 1) provides only
`ScipDocument`, `ScipStatus`, `ConsensusRules { consensus_version,
activations: BTreeMap<Height, u32> }` and the pure height resolver
`current_consensus_rules`. `src/blockchain/consensus_manager.rs` wraps those
types but its `activations` map is built empty at construction — there is no
way for the chain itself to decide that an activation happened. `docs/SCIP/`
documents the process (Idea → Draft → Review → On-chain signaling → ≥75% over
N blocks → Activation height → Finalized, `analytics/ARCHITECT.md` §8.1) but
`SCIP-0001` is a document-only genesis-key proposal. Every Stage 5 consensus
change (tail emission, EIP-1559, threshold mempool, AA, staking types) needs a
working, deterministic, reorg-safe activation path (invariant #21).

Two constraints shape the design:

1. **Selfish-signaling resistance** — counting *blocks* lets a miner with a
   tiny target signal cheaply. Threshold must be measured over **cumulative
   work** (`work_from_target`, `crates/strangecoin-core/src/consensus.rs:438`).
2. **Reorg safety / determinism** — a closed window must not change when a
   fork crosses its boundary; otherwise two nodes could derive different
   activation heights. No wall clock or RNG anywhere in the tally path.

## Decision

### 1. Signal field (pre-mainnet breaking)

`BlockHeader` gains `scip_signals: u64` — a bitmask where bit `n` means
"this block signals support for SCIP-`n`" (bits `1..=63` usable; bit `0`
reserved = "no SCIP"). `Block` mirrors the field; `header()` / `from_header()`
carry it. The canonical header encoding (`serialize_header`) appends the mask
as 8 BE bytes **after** `receipts_root`; `FORMAT_VERSION` bumps `7 → 8`,
`HEADER_WIRE_LEN` `221 → 229`, and both decoders reject strict length/version
mismatch as before. This changes every block/header hash, so
`EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH` are regenerated in
the same code commit via `cargo run --example print_genesis_hashes`.

The bump is a hard fork on a chain that does not exist yet: mainnet is
blocked by SCIP-0001 + BUG-S1-013/015. Changelog 5.0.0 breaking list is
updated by S5-VER-P02 (FBP10 — no Changelog edit before the release commit).

### 2. Window and threshold

- `SCIP_WINDOW_BLOCKS = 2016` windows are anchored to **absolute heights**:
  window `k` covers `[k*2016, (k+1)*2016)`. No sliding windows (a sliding
  window would let a reorg shift the tally).
- For a given SCIP id, over a fully populated window:
  `support_work = Σ work_from_target(header.target) where bit is set`,
  `total_work = Σ work_from_target(header.target) over all blocks`.
  `work_from_target` returns a `U256` (`[u64; 4]` LE limbs); sums use the
  existing saturating `u256_add`.
- Support passes with integer arithmetic `support_work × 4 ≥ total_work × 3`
  (≥75%). No floats, no division rounding. Empty window (`total_work == 0`)
  never activates.
- `evaluate_window(headers, scip_id) -> WindowTally` and `should_activate(...)` are
  pure functions over `&[BlockHeader]` in `core::governance` (0 I/O).
  Property tests cover empty windows, exact thresholds, window boundaries and
  U256 extremes.

### 3. Closed windows, reorg safety, persistence

A window is **closed** when the canonical tip reaches its last height. On
close, `WindowTally` is written to the node's `meta` CF under
`scip/window/{window_index:BE u64}` and is **frozen forever**: a later reorg
that tries to rewrite blocks inside a frozen window is rejected at adoption
(fail-closed). The open window is always recomputed from the canonical chain
prefix. This is the reorg-safety contract: "reorg through boundary does not
change a closed window".

`ActivationRecord { scip_id, consensus_version, activation_height }` is
persisted under `scip/activation/{scip_id:BE u32}` in the same atomic
`WriteBatch` as the block save (`state_cache.rs::save_state_engine`, mirroring
the ACP lifecycle pattern in `src/storage/acp_lifecycle.rs`). Core stays 0 I/O;
`src/storage/scip_registry.rs` holds all persistence. Restart loads records
from `meta` CF; if the keys are absent (fresh DB or upgrade from v4), the
registry is recomputed from the available chain.

### 4. Activation formula and finality

`activation_height = (window_index + 1) * 2016 + ACTIVATION_DELAY`, with
`ACTIVATION_DELAY = 2016` on mainnet/testnet (≈3 months at 600 s/block,
ARCHITECT §8.3) and a small configurable delay on regtest/devnet so that
tests reach activation without mining 4032 blocks. The delay is a
chain-specific constant, not a wall-clock value.

Activations are monotone and final (candidate invariant #35):

- one record per `scip_id`; a second activation, a revoke, or a lower
  `activation_height` returns `GovernanceError` and is never persisted;
- two different SCIPs activating at the same height resolve by **max
  `consensus_version`** (deterministic tie-break) when building
  `ConsensusRules.activations`;
- `ConsensusManager` sources its per-height version from the registry, so old
  versions are accepted up to the activation height and rejected after it
  (ARCHITECT §8.2); block building uses the same resolver.

### 5. Surface

- `sc_getScipStatus {scip_id}` → `{scip_id, window{index, start_height,
  end_height, support_work, total_work, support_bps, threshold_bps},
  activated, activation_height, consensus_version}` — built from an ordered
  `BTreeMap` so repeated calls are byte-identical (determinism rule #23).
- WS: `ChainEvent::ScipActivated { scip_id, activation_height }` and
  `SubscriptionKind::ScipActivations`, using the existing bounded channel and
  drop-with-resub-hint path (AI-P07 precedent).
- CLI: `sc scip list|status <id> --data-dir <path>`; devnet-only override
  `sc devnet scip activate <id> --at <height>`, accepted **only** when
  `chain_id == 3` and the devnet flag is set; mainnet/testnet reject
  fail-closed.

### 6. SCIP numbering (FBP)

The plan named the AA proposal `scip-0002-aa-activation.md`, but
`docs/SCIP/scip-0002-state-root-enforcement.md` already occupies slot 2. The
new documents are therefore **SCIP-0003** (EIP-1559), **0004** (tail
emission), **0005** (threshold mempool) and **0006** (AA activation); the
historical 0002 file is untouched. References in `analytics/prompt-stage5.md`
and `analytics/BACKLOG.md` §5 are corrected in this decision commit.

## Consequences

### Positive

- Stage 5 consensus prompts have a single, testable activation path; no
  consensus change can silently bypass SCIP + activation height.
- Work-weighted tally defeats cheap signaling by low-work miners; frozen
  windows make activation heights identical across reorgs and restarts.
- All new functions are pure over headers; no clock or RNG enters consensus.

### Negative

- Header format break and genesis hash regeneration touch every header
  literal and golden vector in the workspace (pre-mainnet acceptable).
- A deep reorg that crosses a frozen window is rejected — a deliberate
  availability trade-off for activation determinism.
- `u64` mask caps signalable SCIP ids at 63; beyond that needs a new SCIP.
- Snapshot import (ADR-0026) does not carry `meta` CF extras: windows older
  than `chain_base` report `available: false` on a snapshot-only node and
  activation history is rebuilt from the full chain. Recorded as an honest
  residual for an ADR-0026 amendment (Stage 5+), not fabricated here.

### Neutral

- `current_consensus_version` (hardcoded initial version 1, no production
  caller) is left intact; the registry feeds `current_consensus_rules` /
  `ConsensusManager::expected_version` instead.
- The devnet override is a CLI-only operation on a regtest database; it is
  never read on mainnet/testnet paths.

## Alternatives

- **Block-count threshold** — rejected: cheap to game with tiny-work blocks.
- **Sliding windows** — rejected: reorg can shift the tally and hence the
  activation height.
- **Signals in coinbase / transaction payload** — rejected: hides support
  from header-only light clients and mixes consensus signaling into a
  user-controlled field.
- **Explicit `activation_height` in SCIP front matter only** — rejected as
  the sole source: without on-chain measurement a single operator could
  declare activation; kept as a documented override input for devnet only.

## Related

- `analytics/ARCHITECT.md` §8.1–§8.3 (SCIP process, ≥75%, 3-month warning)
- `docs/SCIP/README.md`, `docs/SCIP/scip-0000-process.md`
- `crates/strangecoin-core/src/governance/scip.rs`, `src/blockchain/consensus_manager.rs`
- `src/storage/acp_lifecycle.rs` (meta-CF versioned record pattern)
- Stage 5 prompt §S5-core-P01 (КГ + artifacts), §3 gate 2 (amendment-first)
- ADR-0008 / ADR-0024 (schema versioning), ADR-0026 (snapshot format)
