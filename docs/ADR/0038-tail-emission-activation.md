# ADR-0038: Tail emission activation

## Status

Accepted (2026-12-13) — `S5-core-P02` (`analytics/prompt-stage5.md` §S5-core-P02).
This ADR and the SCIP-0004 update are committed **before** the code commit, per
the Stage 5 amendment-first gate (§3 #2, BF-S4-P09 process debt from
`analytics/retro-stage4.md` §5). ADR-0037 (on-chain signaling + activation
registry) is a hard prerequisite: SCIP-4 activation is allocated by that
mechanism, never by an out-of-band flag.

## Context

`crates/strangecoin-core/src/economics/emission.rs` has implemented
`max(base_reward, tail_rate × total_supply)` since Stage 0, but the tail branch
is an **unconditional floor**: it is already live at high supply without any
activation decision. There is no `TAIL_EMISSION_ACTIVATION_HEIGHT`, no gate, no
event and no RPC forecast. `calculate_tail_reward` computes
`total_supply * TAIL_RATE_NUMERATOR` in `u64`, which overflows for
`total_supply > u64::MAX / 6`.

`genesis.json` declares `tail_emission_rate: 0.006` (float) and
`max_supply_pre_tail`, but `GenesisConfig` never reads them — live parameters
come from hard-coded core constants. `SCIP-0004` is a Draft that already
rejects the supply-triggered alternative; this ADR fixes the remaining design
choices before any code lands.

Two constraints shape the design:

1. **Determinism / pure core** — `crates/strangecoin-core` has 0 I/O and cannot
   read the node's `ActivationRegistry` in `meta` CF. The activation gate must
   be representable as a pure input to the reward function.
2. **No silent activation** — every consensus rule change goes through SCIP +
   activation height (invariant #21). A supply threshold is history-dependent
   and cannot be a deterministic validation height-gate, so it is rejected.

## Decision

### 1. Activation source

Activation is the explicit `TAIL_EMISSION_ACTIVATION_HEIGHT` allocated by the
S5-core-P01 registry for SCIP-4. The chain itself decides it through the
2016-block signaling window with the ≥75% cumulative-work threshold
(ADR-0037 §2/§4). For regtest/devnet the P01 devnet override
(`sc devnet scip activate 4 --at H`, `chain_id == 3` only) may allocate a small
height; mainnet/testnet allocations are TBD until the mainnet freeze.

**Rejected alternative:** auto-trigger when `total_supply ≥ max_supply_pre_tail`
— supply is a function of chain history and cannot be predicted by a pure
height gate in validation; two nodes replaying a fork could disagree.

### 2. Gate carrier (FBP — read from the committed header)

SCIP-4 is allocated `consensus_version = 3` in `STAGE5_SCIP_VERSIONS`
(`src/governance/mod.rs`). `consensus_version` is already a hash-committed
field of `BlockHeader` (ADR-0037 raised `FORMAT_VERSION` to 8), and the node
already rejects any block whose version differs from
`ConsensusManager::expected_version(height)`. Therefore:

- **Core** (pure): `block_reward_at_height_with_gate(height, total_supply,
  chain_id, tail_active: bool) -> u64`; `apply_non_genesis` derives
  `tail_active = block.consensus_version >= TAIL_EMISSION_CONSENSUS_VERSION`
  from the `Block` already in scope. No registry access, no I/O, no new
  header field and no further format bump.
- **Node** (authoritative): the mining path derives the same boolean from
  `self.rules.expected_version(height)` (registry-derived).
- The existing 3-argument `block_reward_at_height_for_chain` remains as a
  documented compatibility wrapper (always-on tail floor), so existing tests
  and forecasting callers keep compiling.

**Invariant (monotone allocation):** Stage 5 versions are allocated in SCIP
order (3→2, 4→3, 5→4, 6→5) and may only activate in that order. A parity test
asserts `expected_version(h) >= 3 == registry.is_activated(4, h)`; a higher
version activating before SCIP-4 is a fail-closed governance error. `>= 3` is
a max-version predicate, not a per-SCIP bit — the ordering invariant is what
makes it equivalent to the per-SCIP predicate. This is the accepted trade-off
in place of threading `Option<u64>` through every `apply_block` call site.

### 3. Reward formula and fixed-point arithmetic

- Before activation: `halving_schedule(height)` only — `INITIAL_REWARD >>
  (height / HALVING_INTERVAL)`, saturating at 64 halvings.
- After activation: `max(halving_schedule(height), tail_reward(total_supply))`.
- `tail_reward = (total_supply as u128 * tail_rate_num as u128) /
  (tail_rate_den as u128 * BLOCKS_PER_YEAR as u128)`, then saturating cast to
  `u64`. Defaults: `num = 6`, `den = 1000`, `BLOCKS_PER_YEAR = 52560`
  (0.6%/year, Monero value). No floats anywhere on the consensus path.
- Invariant #6 is enforced identically before and after activation: a
  coinbase above the expected reward is rejected; under-issuance stays legal.

### 4. Regtest behavior (FBP)

`REGTEST_REWARD = 0` applies **only while tail emission is inactive**. Once
SCIP-4 activates on a regtest chain, that chain follows the same formula as
every other chain (with the genesis/devnet-supplied rate constants). Without
this, the activation switch is invisible in devnet coinbases and the required
e2e test could only observe it through a pure function with a foreign
`chain_id`. Existing regtest tests mine far below the activation height and are
unaffected.

### 5. Genesis schema

`src/consensus/mod.rs::GenesisConfig` replaces the unused
`tail_emission_rate: f64` with integer `tail_rate_num: u64` /
`tail_rate_den: u64` and adds `tail_emission_activation_height: Option<u64>`
(`null` in `genesis.json` / `genesis-testnet.json` until mainnet freeze;
`max_supply_pre_tail` is retained as documented metadata). The block layout is
unchanged, so `EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH` are not
regenerated. `tests/genesis_key.rs` whitelist is updated in the code commit.

### 6. Observability

- `NodeEvent::TailEmissionActivated { activation_height }` is published once,
  at the activation height only, from the block-application path; all fields
  are height-derived (no wall clock, no RNG).
- `sc_getEmissionInfo [height | "latest"]` returns `{phase, activationHeight,
  blockReward, tailRateNum, tailRateDen, totalSupply}` as an ordered JSON
  object with hex quantities and byte-identical repeated output. `phase` is
  `initial` or `tail`; a deterministic forecast never depends on the clock.
- WS: `ChainEvent::TailEmissionActivated` and
  `SubscriptionKind::TailEmissionActivations` reuse the bounded channel and
  drop-with-resub-hint path from ADR-0037 / AI-P07.

## Consequences

### Positive

- The security budget no longer collapses when halving reaches zero; the tail
  is gated by the same reorg-safe SCIP process as every other Stage 5 change.
- Fixed-point `u128` arithmetic removes the `u64` overflow at extreme supply.
- Regtest/devnet can exercise the full signaling → activation → formula path
  at small heights.

### Negative

- Pre-activation chains reject the tail floor even at high supply: a hard
  fork at the activation height. Since mainnet is not launched, this is
  acceptable pre-mainnet (Changelog 5.0.0 breaking list is written by
  S5-VER-P02, FBP10).
- The pure core API accepts `tail_active` from its caller; only the node
  verifies that the header version matches the registry. Direct core callers
  (tests/stateless tools) must supply a consistent flag themselves.
- `>= 3` is a max-version predicate; the monotone-activation invariant must be
  preserved by later SCIPs (parity/guard test in this prompt).

### Neutral

- The old 3-argument reward function stays for compatibility; the new gated
  function is additive.
- `tail_emission_activation_height: null` is an honest "TBD" for public
  networks, not a fabricated height.
- No `FORMAT_VERSION` bump: the header field carrying the gate already exists.

## Alternatives

- **Supply-triggered activation** — rejected (history-dependent, not a
  deterministic height gate).
- **Dedicated header flag + `FORMAT_VERSION` bump** — rejected: a second
  header-layout fork one prompt after ADR-0037 would regenerate genesis
  hashes and every golden vector for no semantic gain.
- **Explicit `Option<u64>` activation height threaded through
  `apply_block`** — rejected for this prompt: it changes the public core API
  and the witness/stateless call chain; the hash-committed version field is
  sufficient once activation ordering is fixed.
- **Keep regtest at zero forever** — rejected: it hides the e2e formula
  switch and forces tests to use a foreign `chain_id`.

## Related

- ADR-0037 (SCIP signaling + registry), SCIP-0004 (tail emission)
- `analytics/ARCHITECT.md` §7.1 (security budget), §8 (SCIP process),
  §5 (invariant #6)
- `crates/strangecoin-core/src/economics/emission.rs`,
  `crates/strangecoin-core/src/state/inner.rs`,
  `src/blockchain/block_executor.rs`
- `analytics/prompt-stage5.md` §S5-core-P02 (КГ + artifacts), §3 gate 2
