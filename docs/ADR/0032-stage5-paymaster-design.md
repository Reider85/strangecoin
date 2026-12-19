# ADR-0032: Stage 5 Paymaster — on-chain deposits, sponsor policy and `postOp` (V-48/V-64)

## Status

Accepted (2026-12-19) — `S5-core-P06` (`analytics/prompt-stage5.md` §S5-core-P06).
This ADR is committed **before** the code commit per the Stage 5 amendment-first
gate (§3 #2, BF-S4-P09). ADR-0041 (AA / `UserOperation` / EntryPoint `0x08`),
ADR-0039 (EIP-1559 fee floor), ADR-0037 (SCIP registry) and ADR-0028 (agent
identity = wallet identity) are hard prerequisites: sponsorship only exists on
the UserOp path, activates with SCIP-6 (`consensus_version >= 5`) and inherits
the paymaster solvency rule (candidate invariant #33).

**Numbering FBP:** ADR-0032 is a reserved BACKLOG §5 slot ("paymaster"). No
renumbering is needed; ADR-0041 §Related and `analytics/prompt-stage5.md:34`
both point at this slot.

## Context

Stage 4 left `agent_sponsorTx` (and its three sibling `agent_*` methods) as an
honest typed stub: `AgentError::NotImplemented` → JSON-RPC `-32601`
(`crates/strangecoin-api/src/methods.rs:82-86`, `error.rs:77-80,121-123`). The
agent UI/console likewise short-circuits those four names client-side
(`tools/agent-console/src/pages/Playground.tsx:19-25`), and the node activity
adapter inserts an `available: false` sponsor row (`src/api/mod.rs:834-838`).
`docs/spec/agent_integration.md:203-219,307-325` documents the intended
two-signature flow and the request shape (`session_id`, `unsigned_tx`,
`paymaster_address`).

Stage 5 / S5-core-P05 added protocol-level AA: the standalone canonical
`UserOperation` codec v1 (`crates/strangecoin-core/src/aa.rs`,
`USER_OP_FORMAT_VERSION = 1`), the isolated `UserOperationMempool`
(`MempoolTrait`, candidate #32), the `EntryPoint` precompile `0x08` with a
context-aware delegated `validateUserOp` path
(`crates/strangecoin-vm-wasm/src/lib.rs:140-205`), the opt-in bundler and the
`[aa]` config table. `paymaster_and_data` is already an opaque, length-prefixed
and size-capped field (`MAX_USER_OP_PAYMASTER_DATA = 4096`), and
`aa::paymaster_address()` parses a BE length + UTF-8 address prefix
(`aa.rs:172-188`). The only solvency check today is #33: a **node-side**
`paymaster_deposits: HashMap<String, u64>` ledger
(`src/blockchain/blockchain_facade.rs:100-102,746-782`) feeding
`aa::validate_user_op_admission` (`aa.rs:334-379`). The token-paymaster example
is a deliberately trapping WAT stub (`crates/strangecoin-vm-wasm/examples/
aa_contracts.rs:78-83`), and all Stage 5 gap documents defer the real design to
this prompt (`docs/stage5/INVARIANTS_ENFORCED.md:34-39`,
`RESIDUAL_RISKS_STAGE6_PLUS.md:12-14`, `THREAT_MODEL_STAGE5.md:28-29`,
`docs/SCIP/scip-0006-aa-activation.md:93-95`).

V-48 (ARCHITECT §19.6 / `docs/spec/agent_integration.md:486`) is "Sponsor
paymaster DoS — агент спамит sponsor-tx, истощая paymaster balance"; Stage 5
tracks the quota-bypass extension as V-64
(`docs/stage5/THREAT_MODEL_STAGE5.md:28-29`). **ID collision:** V-48 in
`docs/security/THREAT_MODEL.md:968-981` is the already-mitigated wire snapshot
vector (S4-res-P01); this ADR extends the *agent-namespace* meaning and never
overwrites that row.

Facts that constrain the design:

- Paymaster deposits must become **on-chain** state (ADR-0041 §7 gap note,
  `docs/stage5/INVARIANTS_ENFORCED.md:36`): contract storage is the authority,
  the node-side `HashMap` is removed, not merely duplicated.
- Contract storage writes flow through the `sc.storage_read` / `sc.storage_write`
  host functions into the frame overlay and the Sparse Merkle storage root
  (`crates/strangecoin-vm-wasm/src/host/storage/mod.rs:1-4`); a read-only VM
  frame (`src/blockchain/read_only.rs`) can query the deposit without mutating
  consensus state.
- The pure part of `dispatch_precompile` has no `ExecutionContext` and cannot
  host a paymaster hook; the context-aware `execute_precompile` path already
  special-cases `0x08` at depth 0 for `validate_user_ops`
  (`crates/strangecoin-vm-wasm/src/lib.rs:223-225`) and is the only place that
  can run policy + `postOp` with bounded gas and state access.
- Reusing `paymaster_and_data` as the sponsor envelope avoids a
  `FORMAT_VERSION` bump, shared-header change and genesis rehash (precedent:
  the UserOp codec's independent version namespace, ADR-0041 §1/§2).
- Determinism (V-21): quotas are height-window based, `postOp` uses receipt
  gas and integer arithmetic, no wall clock / RNG in any consensus or
  admission decision; wall clock stays in the API auth edge and the ops-only
  faucet wrapper (`docs/spec/faucet.md:106-118`).
- Honesty closeout: all four `-32601` stub branches, the SDK/Python stubs, the
  console short-circuit and the `available: false` sponsor row must disappear
  in the same code commit (КГ grep-gate, `prompt-stage5.md:376`). Full AA/fee
  UX stays in S5-ui-P02 (gate §4), but the *data* must be live now.

## Decision

### 1. Activation and scope

- No new transaction type, consensus version or `FORMAT_VERSION` bump. The
  paymaster hook is reachable only on the UserOp path, which is itself gated
  by SCIP-6 (`consensus_version >= 5`, registry-derived height). Before
  activation `agent_sponsorTx` fails closed with a typed error, never a
  fabricated sponsorship.
- The `UserOperation` codec stays v1. The sponsor payload lives entirely
  inside the existing opaque `paymaster_and_data` byte string; no new shared
  wire tags or header fields are introduced.

### 2. On-chain deposits (`deposit` / `withdraw`)

- A WASM `PaymasterContract` (reference example in
  `crates/strangecoin-vm-wasm/examples/aa_contracts.rs`, plus an account/paymaster
  scaffold) owns deposits in its contract storage:
  keys `pm/deposit/<agent_address>` (BE u64 balance),
  `pm/sponsor/<userop_hash> -> (agent, height_window)` for replay protection.
- `deposit` is a regular `Call` with value to the paymaster contract;
  `withdraw` is authorized by the agent's own signature over a canonical
  `(agent, amount, nonce)` payload checked by pure helpers in `core::aa`.
- Admission solvency (#33) reads the deposit with a bounded read-only VM frame
  (`read_only_call`) against the paymaster contract; the node-side
  `paymaster_deposits` HashMap and its `set_paymaster_deposit` dev seam are
  removed. `aa::validate_user_op_admission` keeps its `deposit` argument — it
  is now sourced from on-chain state rather than the node ledger.
- `faucet fund-paymaster` (testnet/regtest only, fail-closed like every faucet
  path) submits the deposit transaction with the faucet's own hot wallet and
  explicit nonces (`HotWallet::fund_with_nonce`), never reads node keys.

### 3. Sponsor envelope and two-signature flow

- `paymaster_and_data` layout (v1): `u32 BE` address length + UTF-8 paymaster
  address + 32-byte paymaster signature + bounded policy payload. The agent's
  own signature stays in the existing `UserOperation.signature` field.
- `paymaster_signature = secp256k1_sign(blake3(canonical_user_op_bytes ||
  agent_id || window_be))`, derived from a deterministic node paymaster subkey
  (`HKDF(agent_subkey_seed, "paymaster_v1")`, precedent
  `escrow_submitter_v1` / `aa_bundler_v1`). No OS RNG on the signing path.
- The sponsor RPC request keeps the spec §5.3 shape (`session_id`,
  `unsigned_tx`, `paymaster_address`) and reuses AI-P06 session authorization
  (`SessionPermission::SponsorTransactions`). It produces a sponsored
  `UserOperation`, checks policy + quota + deposit, submits it through the
  existing isolated pool/bundler, and returns the real `user_op_hash` plus a
  real sponsorship record — no fabricated fields.

### 4. Sponsor policy hook and V-48/V-64 mitigation

- Config table `[paymaster]` (opt-in, `config.toml` + restart, never a live
  toggle): `whitelist` (agent ids/addresses), `quota_window_blocks` (height
  window, SCIP window 2016 as default), `per_agent_quota`, `max_gas_per_op`,
  `allowed_methods`, `deposit_floor`, `rate_limit_per_minute`.
- **Quota** is a node-side anti-DoS counter in `Cf::Meta` under
  `paymaster/quota/<agent_id>/<window>` (8-byte BE, `window = height /
  quota_window_blocks`, height taken from the injected facade tip). Quota and
  replay decisions are pure functions of `(counter, height, policy)`;
  `check_sponsorship_at(...)` follows the `_at` injected-clock precedent.
- **Rate limit** reuses `crates/strangecoin-api/src/rate_limit.rs`
  (`try_consume_at`, bounded keys, fixed point) keyed by agent id, plus the
  existing per-session API bucket at the auth edge.
- **Deposit floor** is enforced on-chain by `postOp` and mirrored as a node
  pre-check: below floor → `PaymasterInsolvent` and a `tracing::error!` alert
  before any sponsorship (same pattern as `HotWallet::assert_funds`).
- Together these close V-48 (agent sponsor spam draining the paymaster) and
  V-64 (quota bypass). Global reputation/slashing stays Stage 6+ residual.

### 5. `postOp` gas-actual accounting (same block)

- At bundle execution, the context-aware EntryPoint calls the paymaster's
  `postOp` with `(user_op_hash, actual_gas, declared_gas, agent)` after the
  inner call, with a bounded gas allowance. The actual gas comes from the
  frame's gas accounting in the same block — not from a later receipt-only
  sweep.
- Integer arithmetic only: `over = declared - actual` → refund `over *
  effective_gas_price` to the contract deposit; `under = actual - declared` →
  debit from the same deposit; insufficient balance → the sponsored operation
  fails with a typed `PaymasterInsolvent` and no state change for the op, but
  the enclosing block stays valid (honest failure, never silent success).
- `postOp` re-checks the stored sponsor record and deletes it (replay guard),
  and re-validates the deposit floor after settlement.

### 6. Typed errors and honesty closeout

- New `AgentError` variants: `QuotaExceeded` (`-32020`),
  `PaymasterInsolvent` (`-32021`), `PolicyDenied` (`-32022`).
  `AgentError::NotImplemented` and its `-32601` mapping are deleted (the
  `RpcError::MethodNotFound` → `-32601` mapping for genuinely unknown methods
  remains).
- The four sponsor methods become real implementations; SDK (Rust/Python/TS),
  `InProcessAgentActivityBackend`, the agent console playground and the
  activity feed expose live sponsorship data. The `available: false` sponsor
  row and `STUB_METHODS` short-circuit are removed in the same commit.
- `docs/agents/cookbook.md` replaces the "use batched transfer instead" note
  with a real zero-balance-agent sponsor scenario; all spec error tables and
  Changelog 5.0.0 honesty lines are updated.

## Consequences

### Positive

- `agent_sponsorTx` is live end-to-end: zero-balance agent → sponsored
  UserOp → bundle → block → receipt, with real hashes and no fabricated data.
- Deposits and `postOp` accounting live in on-chain contract storage, so
  solvency is verifiable from state and candidate #33 keeps a single source
  of truth.
- V-48/V-64 have three independent, deterministic mitigations (quota, rate
  limit, deposit floor) plus replay protection.
- No shared format/genesis bump; the UserOp v1 wire contract of ADR-0041 stays
  intact.

### Negative

- The context-aware EntryPoint gains a second VM seam (`postOp`) besides
  `validateUserOp`, so differential/e2e coverage must include gas-accounting
  divergence tests.
- A height-window quota store adds a `Cf::Meta` key family and a config table;
  the node must stay in sync with the paymaster contract's policy for the
  admission path (contract remains authoritative for settlement).
- Underestimate settlement can fail the sponsored op; agents see an honest
  typed error rather than a guaranteed "free" execution.

### Neutral

- V-48 in `docs/security/THREAT_MODEL.md` keeps its wire-snapshot meaning;
  Stage 5 docs reference the sponsor vector as V-48 (agent namespace) / V-64.
- Full AA/fee UX (new screens, i18n, a11y) remains gated in S5-ui-P02.
- Bundler censorship (V-62) and DKG/residual Stage 6+ items are unchanged.

## Alternatives

- **Keep the node-side deposit HashMap** — rejected: contradicts ADR-0041 §7
  and `docs/stage5/INVARIANTS_ENFORCED.md:36`, and solvency would not be
  verifiable from consensus state.
- **Put the sponsor signature in a new `Transaction` variant** — rejected:
  would bump `FORMAT_VERSION`, regenerate genesis hashes and expand every
  consensus match arm; the opaque `paymasterAndData` field already exists.
- **Node-side `postOp` after inclusion** — rejected: accounting would live
  outside the state root and could diverge from consensus gas; same-block
  bounded hook keeps a single deterministic source.
- **Wall-clock quota windows** — rejected: V-21 determinism requires height
  windows (precedent `agent_session` TTL, `sweep_timeouts_at`, faucet UTC-day
  isolated in the ops wrapper only).

## Related

- ADR-0041 (AA core / EntryPoint `0x08`), ADR-0039 (fee floor), ADR-0037
  (SCIP registry), ADR-0028 (agent identity), ADR-0015 (precompiles).
- SCIP-0006 (AA activation), `analytics/prompt-stage5.md` §S5-core-P05/P06.
- `docs/spec/agent_integration.md` §4.3/§5.3/§8,
  `docs/spec/{rpc_api,agent_console,sdk,faucet}.md`,
  `docs/stage5/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE5,RESIDUAL_RISKS_STAGE6_PLUS}.md`.
