# ADR-0041: Account Abstraction — UserOperation, EntryPoint 0x08, Bundler (SCIP-0006)

## Status

Accepted (2026-12-18) — `S5-core-P05` (`analytics/prompt-stage5.md` §S5-core-P05).
This ADR and the SCIP-0006 update are committed **before** the code commit per
the Stage 5 amendment-first gate (§3 #2, BF-S4-P09). ADR-0037 (on-chain
signaling + activation registry), ADR-0015 (precompile list), ADR-0028
(agent identity = wallet identity) and ADR-0039 (EIP-1559 fee floor) are hard
prerequisites: SCIP-6 activation is allocated by the P01 registry
(`STAGE5_SCIP_VERSIONS` entry `(6, 5)` → `consensus_version = 5`), never by an
out-of-band flag.

**Numbering FBP:** `analytics/ROADMAP.md` reserves ADR-0041 for "Light client
protocol". That slot is still free and the Stage 5 consensus track needs a
decision document for AA before code; ADR-0041 is therefore allocated to AA.
The light-client decision keeps its reserved number and must use the next free
slot when it lands (precedent ADR-0040's ROADMAP "Slashing conditions" FBP).

## Context

Stage 4 delivers batched transactions only as a WASM contract (`core::batch` +
`examples/batch_executor.rs`): one outer signature, N calls, no per-operation
validation, gas sponsorship or recovery policy. Protocol-level AA
(ARCHITECT §7.6, BACKLOG §5 "AA protocol-level") needs a separate
`UserOperation` pool, an `EntryPoint`, a bundler role, session keys, social
recovery and paymaster gas sponsorship (the last is the separate `S5-core-P06`
/ ADR-0032 prompt).

Facts that constrain the design:

- Adding a precompile extends ADR-0015's reserved range `0x01..=0x07`; precompile
  addresses `0x00..0xff` are reserved for native code and `create` rejects
  deploying there. `0x08` is the next free slot.
- `dispatch_precompile(callee, data)` is a **pure** function with no
  `ExecutionContext`, account state or code registry. Delegated `validateUserOp`
  needs a `staticcall` into an attacker-controlled account contract, so the
  pure router alone cannot host the EntryPoint.
- `state::inner::apply_call` treats any `to` without a `ContractAccount` as a
  plain EOA transfer with zero gas. A top-level `CallTx` to `"0x08"` therefore
  never reaches the precompile unless the EntryPoint path is special-cased.
- Gas determinism (V-21): precompile costs are consensus rules; validation gas
  must be hard-bounded, since an attacker-controlled account could otherwise
  consume unbounded block gas during `validateUserOp`.
- `FORMAT_VERSION = 10` after ADR-0040; genesis hashes are pinned in
  `consensus.rs` and regenerate on every shared-format bump. A standalone
  UserOperation codec has its own version byte and does **not** move the shared
  version (precedent `WITNESS_FORMAT_VERSION`, `ENVELOPE_FORMAT_VERSION`,
  `ACCOUNT_FORMAT_VERSION`).
- No `MempoolTrait` exists in the repository: there are two independent
  concrete pools (`Mempool`, `SealedMempool`). The prompt's "impl
  `MempoolTrait`" therefore requires introducing the trait.
- Invariant #20 (fee split) and #12 (txid commitment) must remain enforced;
  candidate invariants #32 (pool isolation) and #33 (paymaster solvency before
  inclusion) are added by this prompt.
- Determinism: session-key TTL is a block height, never wall clock; guardian
  signatures are sorted by address before bundling; no RNG in the UserOp path.

## Decision

### 1. Activation source and gate

- **Core (pure):** `aa_active = block.consensus_version >=
  ACCOUNT_ABSTRACTION_CONSENSUS_VERSION (= 5)`; no registry access, no I/O.
- **Node (authoritative):** mining, UserOp admission and bundling use
  `ConsensusManager::expected_version(height) >= 5`.
- Before activation `eth_sendUserOperation` and `0x08` dispatch are rejected as
  unknown; no AA surface is advertised. `validate_version_order` keeps the
  max-version predicate equivalent to the per-SCIP predicate while Stage 5
  versions activate in allocation order (same trade-off as ADR-0038/0039/0040).
- Regtest/devnet use the P01 registry override at small heights
  (`sc devnet scip activate 6 --at <height>`); the mainnet/testnet activation
  height is TBD until the mainnet freeze.

### 2. UserOperation format (canonical, version 1)

- New pure module `strangecoin_core::aa`:
  `UserOperation { sender, nonce, init_code, call_data, gas_limits{validation,
  execution}, max_fee_per_gas, max_priority_fee_per_gas, paymaster_and_data,
  signature }` with its own `USER_OP_FORMAT_VERSION = 1`.
- Canonical binary: version byte, then fixed-width BE scalars and 4-byte BE
  length-prefixed byte strings in the field order above; strict decode rejects
  a wrong version, truncation, absurd lengths and trailing bytes.
- `user_op_hash = blake3(canonical_user_op_bytes)`; this is the id used by the
  pool, `eth_getUserOperationByHash` and receipts. It is a separate namespace
  from `txid` (which remains the commitment over canonical transaction bytes,
  invariant #12) — a bundled UserOp is carried by an ordinary `Transaction::Call`.
- Golden vectors live in `crates/strangecoin-core/tests/user_op_golden.rs`
  (literal hex + negative decode), following the witness/envelope precedent.

### 3. EntryPoint at precompile 0x08 (chosen over a system contract)

- **Decision:** precompile `0x08`, not a system contract. A fixed native entry
  gives deterministic gas accounting and a small audit surface; a system
  contract would add storage-root churn to every validation path and require
  predeploying code in genesis (ADR-0015 reserved range already exists).
- Extension of ADR-0015: `address::is_precompile_address` accepts `"0x08"`;
  `precompiles::dispatch_precompile` routes to a new pure `entry_point` module
  (bundle decode, deterministic gas formula, typed failures). Tests that pinned
  `0x08` as *not* a precompile are updated in the same commit.
- **Context-aware seam:** `WasmiExecutor::execute` adds an EntryPoint branch
  alongside `execute_precompile`. It decodes the bundle from `ctx.input`, and
  for each op builds a child `ExecutionContext` with `read_only = true`,
  `value = 0` and a **hard validation gas cap**
  (`VALIDATE_USER_OP_GAS_LIMIT`, conservative fraction of `BLOCK_GAS_LIMIT`)
  invoking the account contract's `validateUserOp` through the existing
  `staticcall` host path. The child budget overrides the default
  "all remaining fuel" at `host/calls/mod.rs`. A cap breach or revert maps to a
  typed failure — never silent success.
- `state::inner::apply_call` special-cases `to == "0x08"` **before** the
  `is_contract` short-circuit, gated on `aa_active`; pre-activation `0x08`
  calls are rejected as unknown.
- Failure semantics follow ADR-0015: malformed input burns the frame; the VM
  never panics.

### 4. Mempool: one trait, three isolated pools

- Introduce `MempoolTrait` in `strangecoin_core::mempool` (associated `Item`,
  `Id`, `Outcome`, `Error`; `insert`, `get_pending`, `remove`, `len`,
  `is_empty`, `contains`). Implement it for the existing `Mempool` and
  `SealedMempool` via thin adapters and for the new `UserOperationMempool`.
- `UserOperationMempool` is a **separate** node pool (`src/mempool/userop.rs`)
  with `MAX_PENDING_USEROPS`, RBF analogue by `max_priority_fee_per_gas`
  (same integer BPS rule as `RBF_MIN_DELTA_BPS`), deterministic ordering by
  effective tip then `user_op_hash`, fee floor from ADR-0039, and a paymaster
  solvency pre-check (deposit ≥ declared gas limit — candidate #33).
- **Isolation (candidate #32):** a queued UserOp never appears in
  `mempool_transactions()` / `ChainBackend::mempool_entries()` /
  `sc_getMempool`; a plain transaction never appears in `sc_getUserOpPool`.
  Only the bundler reads the UserOp pool.

### 5. Bundler (opt-in) and accounting

- New node role `src/bundler/mod.rs`, gated by `[aa] bundler_enabled`
  (default `false`; config.toml + restart, never a live toggle). When active
  and SCIP-6 is active, the bundler selects pending UserOps by effective tip,
  validates the pure rules and builds one `Transaction::Call` to `0x08` whose
  calldata is the canonical bundle; it is inserted into block assembly before
  `mine_block_inner` (`block_executor.rs`), sharing the existing P03 block-gas
  and fee-floor enforcement. No fee or gas is fabricated.
- `MAX_PENDING_USEROPS` and per-op gas bounds are bounded; the sum of declared
  validation+execution gas is checked against `BLOCK_GAS_LIMIT`.

### 6. Examples, templates and RPC

- Reference WAT examples (`crates/strangecoin-vm-wasm/examples/`): session-key
  validator (scope = target + method selector, TTL = block height), social
  recovery multisig (guardians + threshold, signatures sorted), and the
  paymaster hook (v1 stub in this prompt; the real on-chain deposit/sponsor/
  `postOp` contract lands with ADR-0032 / `S5-core-P06`).
  Follow the `escrow_vault.rs`/`batch_executor.rs` self-dispatch pattern with
  selector-sync guard tests.
- `cargo strangecoin new <name> --account` scaffolds the account template
  (`templates/account/`, same six-file shape as `templates/contract/`).
- RPC: `eth_sendUserOperation`, `eth_getUserOperationByHash`,
  `eth_getUserOperationReceipt`, `sc_getUserOpPool`, with honest unavailable
  typed errors on backends without a UserOp pool. Receipts are tip-only and
  never fabricate logs or gas (pre-existing ADR-0024 limitation).
- `agent_signAndSubmitBatch` and `core::batch` are **not changed**: the UserOp
  path is separate and the one-signature/N-calls semantics stay intact.

### 7. Reputation and determinism

- v1 bundler/paymaster reputation is local and height-based (no slashing, no
  network-wide consensus): a paymaster with insufficient deposit is rejected
  before inclusion; repeated rejected ops are bounded by pool caps. Global
  reputation/slashing is a Stage 6+ residual.
- No `SystemTime::now()`, `thread_rng()` or `OsRng` in the UserOp codec, pool
  ordering, validation or bundling paths. Session-key `valid_after` /
  `valid_until` are block heights; guardian signature order is deterministic.
- All outputs and fee estimates are pure functions of chain state.

## Consequences

### Positive

- Protocol-level AA: per-operation validation, separate admission policy,
  sponsorship hook, session keys and social recovery, with EOA semantics and
  the existing batch contract path untouched.
- Fixed `0x08` precompile gives deterministic gas and a small audit surface.
- Bounded validation gas prevents attacker-controlled accounts from exhausting
  block gas; solvency-before-inclusion (#33) and pool isolation (#32) are
  enforced and tested.
- No shared `FORMAT_VERSION` bump or genesis rehash: the UserOp codec has its
  own version byte.

### Negative

- Hard consensus change at SCIP-6 activation (`consensus_version >= 5`):
  pre-activation nodes reject UserOps and `0x08` calls. Pre-mainnet only.
- The context-aware EntryPoint path is a new seam in `WasmiExecutor`; it must
  be exercised by differential/e2e tests to avoid divergence between pure and
  runtime paths.
- Bundler censorship and centralization are residual (V-62); the v1 trusted
  local reputation has no slashing.

### Neutral

- `current_consensus_version` and `STAGE5_SCIP_VERSIONS` remain as in ADR-0037.
- `sc_getValidatorSet` stayed a PoW-only stub until `S5-core-P07`; ADR-0042 /
  SCIP-0007 replaced it with the real deposit list and `pos_active: false`.

## Alternatives

- **System contract instead of `0x08`** — rejected: storage-root churn on
  every validation path, larger audit surface, genesis predeploy requirement.
- **New `Transaction::Sealed`-style UserOp variant** — rejected: would require
  `FORMAT_VERSION = 11`, regenerate all genesis hashes and golden vectors, and
  expand every consensus match arm. The standalone codec keeps the surface
  small and matches the witness/envelope precedent.
- **Unbounded validation gas** — rejected: anti-DoS requirement (SCIP-0006 §3).

## Related

- ADR-0037 (SCIP signaling + registry), ADR-0039 (EIP-1559 fee floor),
  ADR-0040 (sealed mempool), ADR-0015 (precompiles), ADR-0028 (agent identity),
  ADR-0032 (paymaster, Accepted — `S5-core-P06`: on-chain deposits, sponsor
  policy and same-block `postOp`), ADR-0042 (staking skeleton, Accepted —
  `S5-core-P07`: `ValidatorDeposit`, SCIP-0007, `pos_active: false`).
- SCIP-0006 (AA activation), `analytics/prompt-stage5.md` §S5-core-P05/P06.
- `docs/stage5/INVARIANTS_ENFORCED.md` (#32, #33), `THREAT_MODEL_STAGE5.md` (V-62).
