# ADR-0042: Staking infrastructure placeholder — ValidatorDeposit, validator set, Stage 7 types (SCIP-0007)

## Status

Accepted (2026-12-19) — `S5-core-P07` (`analytics/prompt-stage5.md` §S5-core-P07).
This ADR and SCIP-0007 are committed **before** the code commit per the Stage 5
amendment-first gate (§3 #2, BF-S4-P09). ADR-0037 (on-chain signaling + activation
registry), ADR-0040 (sealed-mempool tx-tag/FORMAT_VERSION bump precedent),
ADR-0041 (AA, standalone codec, deliberately no shared format bump) and ADR-0024
(state root / SMT) are hard prerequisites: the new tx type activates only through
the P01 registry (`STAGE5_SCIP_VERSIONS` entry `(7, 6)` →
`consensus_version = 6`), never through an out-of-band flag.

**Numbering FBP:** `analytics/ROADMAP.md` reserves ADR-0042 for "Staking rewards
distribution" (Stage 7). That decision is still outstanding and keeps its
reserved number (or the next free slot if Stage 7 lands after this document);
ADR-0042 is allocated here to the Stage 5 *infrastructure skeleton* only. No
rewards, slashing, lock-up or PoS consensus rules are decided by this ADR.

## Context

- ARCHITECT §7.5 fixes the future PoS parameters (min stake 1000 SC, max 5%),
  but PoS/Casper FFG/BLS12-381 is an explicit Stage 7 anti-goal.
- Stage 4's `sc_getValidatorSet` is an honest PoW-only stub
  (`crates/strangecoin-api/src/sc.rs:37-42`); `sc_getDeposit` does not exist.
- `Transaction` has five variants (`Transfer`, `Create`, `Call`, `Sealed`,
  `Reveal`); `FORMAT_VERSION = 10` after ADR-0040/SCIP-5. Adding a variant moves
  the shared version byte and therefore regenerates all genesis hashes and
  golden vectors (precedent: 9 → 10 in P04).
- `state::inner::State::balances` is the sole input to `root_after_inner`
  (`crates/strangecoin-core/src/state/mod.rs:66`); the SMT commits to account
  keys, balances, nonces and contract roots. A staking ledger stored *outside*
  `balances` would not be committed by invariant #19 and would require a new
  root field plus a new witness format.
- Balances keys are arbitrary strings in storage; bech32 addresses never begin
  with `stake/`, so a domain-separated prefix cannot collide with a wallet
  address. Raw balance mutations in the monolith are already gated by
  `tests/balances_gate.rs` (this design needs none — all mutations are in pure
  core).
- Determinism and honesty rules of `prompt-stage5.md` §0 forbid wall clock,
  RNG, hardcoded fixtures and fake "live" responses.

## Decision

### 1. Activation: dedicated SCIP-0007, not the SCIP-0006 packet

`ValidatorDeposit` is a **new canonical transaction variant**, not a UserOp or a
precompile call. Folding it into SCIP-6 would couple a shared-format/consensus
change to AA, contradict ADR-0041's "no shared `FORMAT_VERSION` bump" decision
and force a wider ADR-0041 amendment. Therefore:

- `SCIP-0007` (Draft), pre-mainnet `consensus_version = 6`, added to
  `STAGE5_SCIP_VERSIONS` as `(7, 6)`; activation height is derived from the P01
  registry (regtest/devnet override `sc devnet scip activate 7 --at <height>`,
  mainnet/testnet signaling only).
- Before activation the unknown transaction type is rejected with a typed
  `CoreError` in core and a typed node error at the admission edge; the gate is
  checked in both `apply_non_genesis` and `unapply_non_genesis`.
- Slot 0002 remains occupied by state_root enforcement; SCIP-0006 remains
  AA-only. `docs/SCIP/scip-0006-aa-activation.md` §5.5 is amended to name this
  decision instead of leaving it open.

### 2. Transaction and wire format

- `ValidatorDepositTx { validator: String, amount: u64 }` (amount in atomic SC
  units); `Transaction::ValidatorDeposit` with serde tagged/untagged support and
  all accessors (`sender`, `receiver`, `nonce`, `chain_id`, `signature`, `fee`,
  `value`, `is_coinbase`).
- Canonical tag `TX_TAG_VALIDATOR_DEPOSIT = 5`; encoder/decoder arms and the
  `read_tx_tag` allow-list are extended; `FORMAT_VERSION` moves **10 → 11**.
- Golden vectors, `EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH` and
  `genesis.json` / `genesis-testnet.json` `genesis_hash` are regenerated in the
  same code commit. Pre-mainnet breaking change, recorded in Changelog 5.0.0.

### 3. State-root representation (invariant #19)

A deposit moves `amount` from the validator's normal account into a
domain-separated synthetic account `stake/<validator>` inside `State.balances`:

- `root_after_inner` is unchanged; the SMT already commits to the ledger, and
  no witness-version or header change is needed.
- `total_supply()` is unchanged (conservation); deposit and withdrawal are exact
  inverses, with checked arithmetic and no rewards.
- Ordinary `Transfer` to/from a `stake/…` key is rejected; only the staking
  transition functions may mutate the synthetic account. The prefix is reserved
  and cannot equal a bech32 address.
- Genesis application rejects the variant; fee reservation/gas accounting treat
  it as gas-free consensus bookkeeping.

### 4. Core API and v1 semantics

`crates/strangecoin-core/src/economics/staking.rs` (pure functions only, no I/O,
clock or RNG, integer arithmetic):

- `ValidatorSet` read trait, `Deposit`, `WithdrawalIntent`, `SlashingCondition`
  (enum defined but **inactive**), `STAKING_CONSENSUS_VERSION = 6`.
- Genesis constants: min stake 1000 SC, max 5% of supply, with `u128`
  intermediate arithmetic and saturated casts.
- v1 semantics: withdrawals are **free** (no lock, no penalties) and exposed as
  a pure-core function with unit tests. An on-chain withdrawal transaction/RPC is
  an explicit FBP deferred to Stage 7; deposits are intentionally one-way on the
  wire in v1. No rewards, no slashing, no validator rotation.
- Typed errors: not-active, below-min, above-max, duplicate validator, invalid
  withdrawal.

### 5. Genesis constants and RPC honesty

- `min_stake_sc` / `max_stake_fraction` are added to `GenesisConfig` with
  `#[serde(default = "default_*")]` sourcing core constants and fail-closed
  validation in `load_genesis`. They do not enter the block header bytes; the
  genesis hash changes only because of the shared version byte (§2).
- `sc_getValidatorSet` returns the real deposit list with `pos_active: false`
  (key renamed from the old stub's `active`); `sc_getDeposit {addr}` returns the
  recorded deposit or an honest not-found. Responses are BTreeMap-ordered,
  chain-derived, and contain no clock/RNG fields.

### 6. Determinism and auditability

All new functions are pure from chain state: activation is height-based, amounts
are integers, records are sorted by validator address. Tests: golden codec,
apply/unapply round-trip, differential state root (`root_after` vs
`compute_state_root`), conservation proptest (no rewards/slashing, balances
preserved), pre-activation rejection, and precompile/witness regression.

## Consequences

### Positive

- A real, auditable deposit ledger is committed by the existing state root
  (invariant #19) with no new root field or witness version.
- Independent activation height: staking can be enabled or disabled without
  touching AA or fee-market consensus rules.
- Honest RPC replaces the PoW-only stub without pretending PoS is live.

### Negative

- `FORMAT_VERSION` bump invalidates all golden vectors and genesis hashes
  before mainnet; every node must upgrade in sync (pre-mainnet, documented).
- A reserved `stake/` account namespace must be enforced in every transfer
  validation path.
- v1 deposits cannot be withdrawn on-chain; this is deliberate and recorded as
  an FBP, not hidden.

### Neutral

- `ConsensusPhase::Pos` stays unreachable; `phase_at` remains a placeholder.
- No `[staking]` runtime config is introduced (the rules are consensus/genesis
  data), and no new crate dependencies are added.

## Alternatives

- **Fold into SCIP-0006 / consensus_version 5** — rejected: couples staking to
  AA and weakens the independent gate required by invariant #21.
- **Encode `ValidatorDeposit` as a `Call` to a reserved precompile (AA pattern)**
  — rejected: the prompt explicitly requires a new transaction type and a
  pre-activation unknown-type rejection test.
- **Separate `staking_root` folded into the state root** — rejected: changes the
  root of every block, all golden/witness vectors and the stateless proof path;
  disproportionate for a Stage 7 skeleton.
- **Inactive `SlashingCondition` omitted** — rejected: Stage 7 prep needs the
  type surface even though no rule is active.

## Related

- ADR-0037 (SCIP signaling + registry), ADR-0040 (format-bump precedent),
  ADR-0041 (AA, standalone codec decision), ADR-0024 (state schema / SMT),
  ADR-0032 (paymaster), SCIP-0007 (this activation), SCIP-0006 (AA-only),
  `analytics/prompt-stage5.md` §S5-core-P07, `analytics/ROADMAP.md` §7.5,
  `docs/stage5/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE5,RESIDUAL_RISKS_STAGE6_PLUS}.md`.
