# Strangecoin AI Agent Integration Spec

**Status:** Implemented v1.2 (2026-12-04, `[AI-P06]`) — HD layer live in
`crates/strangecoin-wallet/`; the `agent_*` surface is live on the opt-in
`AgentApiServer` listener (`[rpc] agent_enabled`), with height-based session
TTL in the node's `meta` CF, signer modes `none`/`node_seed`, real VM dry-run
costing and indexer-backed activity. The `OperatorKeystore`/`AgentKeystore`
compile-time split remains a design artifact (ADR-0028 Decision 3). Live
semantics are pinned in ADR-0028 Amendment C.
**Implementation prompts:** `analytics/prompt-stage3.md` §9 `AI-P01`, `analytics/prompt-stage4.md` `S4-core-P02`
**Authoritative ADR:** [ADR-0028](../ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md)
**Related ADRs:** [ADR-0029](../ADR/0029-mcp-server.md) (MCP), [ADR-0030](../ADR/0030-acp-agent-communication-protocol.md) (ACP), [ADR-0031](../ADR/0031-professional-ui-replacement.md) (Professional UI)
**Invariants enforced:** #26 (Agent key isolation)
**Threat vectors mitigated:** V-46 (Agent key theft via MCP stdio pipe)
**Spec version:** 1.2

---

## 1. Overview

Strangecoin is positioned as a **cryptocurrency for AI agents** (ADR-0028).
This spec defines the integration boundary between autonomous AI-agent
runtimes and the Strangecoin node. It covers agent identity, key management,
transaction patterns, and the off-chain agent registry.

Three complementary surfaces serve agent consumers:

1. **MCP server** (`docs/spec/mcp_server.md`, ADR-0029) — LLM-facing facade
   for tool-calling consumers (Claude, GPT, Gemini, open-weight via
   `mcp-cli`).
2. **ACP transport** (`docs/spec/acp_messages.md`, ADR-0030) — agent-to-agent
   wire protocol for task delegation, micropayments, escrow.
3. **Agent JSON-RPC namespace** (`agent_*` methods, Stage 4) — programmatic
   facade for code-first agent runtimes (LangChain, AutoGen, CrewAI,
   Rust-native, TypeScript-native).

This spec is high-level: per-surface details live in `mcp_server.md` and
`acp_messages.md`. Cross-cutting concerns (identity, keys, batched/sponsored
tx) live here.

---

## 2. Agent identity

### 2.1. Definition

An **AI agent** is a secp256k1 EOA (Externally Owned Account) owned by an
agent runtime (a software process that signs transactions autonomously). The
consensus layer treats agents identically to human wallets — agent-ness is a
property of how the key is used, not what the chain records.

- **No new account type.** Agents use the same `secp256k1` curve (ADR-0001)
  and the same bech32 address format as human wallets.
- **No on-chain agent registry.** Anti-goal (ARCHITECT.md §19.7). Agents are
  anonymous EOAs; reputation is an off-chain concern.
- **MetaMask/Ledger compatibility preserved.** An agent address can be
  imported into MetaMask (though the agent runtime, not MetaMask, signs).

### 2.2. Address format

Same as human wallets: bech32 with HRP `rsc1` (regtest), `tsc1` (testnet),
`sc1` (mainnet). Address derivation from secp256k1 pubkey is unchanged from
Stage 0.

### 2.3. HD derivation (BIP-44)

Agents MAY derive sub-keys and session keys via BIP-44 hierarchical
deterministic derivation:

```
Path: m / 44' / 1234' / <agent_id>' / <change> / <index>

  - purpose = 44' (BIP-44)
  - coin_type = 1234' (Strangecoin placeholder; SLIP-44 registration
    pending — AI-P05 opens the PR to satoshilabs/slips#slip-44)
  - agent_id = u32 (the agent's master account index, assigned by the
    agent runtime's key management)
  - change = 0 (external) / 1 (internal — used for session keys)
   - index = u32 (sub-agent index or session index)
```

Implemented by `strangecoin_wallet::DerivationPath` with exact pins
`bip32 =0.5.3` / `bip39 =2.2.2`. String agent ids are mapped to a hardened u31
via `SHA256(agent_id)[0..4] & 0x7fff_ffff`; session ids are mapped to a
non-hardened u31 via `SHA256(agent_id || "/session/" || session_id)[0..4] &
0x7fff_ffff`. Watch-only derivation from an xpub accepts only non-hardened
suffixes. Canonical CLI/SDK spelling: `m/44'/1234'/account'/change/index`.

**Examples:**

- `m/44'/1234'/0'/0/0` — first agent's first external address (default
  agent wallet)
- `m/44'/1234'/0'/0/1` — first agent's second external address (e.g., for
  a specific task counterparty)
- `m/44'/1234'/0'/1/0` — first agent's first session key (short-TTL,
  scoped — see §3)

### 2.4. SLIP-44 registration

Ops action outside the code track (draft `docs/SLIP44-registration.md`,
**not submitted** — recorded by ADR-0028 Amendments A/B; AI-P05 does not
claim a PR): register `coin_type = 1234` as "Strangecoin" with
[satoshilabs/slips#slip-44](https://github.com/satoshilabs/slips). If accepted,
ADR-0028 is amended with the registration link. Until then `1234` stays an
unregistered placeholder used consistently within the Strangecoin ecosystem.

---

## 3. Key management

### 3.1. Key isolation (invariant #26)

The Strangecoin wallet module exposes two non-overlapping keystore types:

```rust
// In crates/strangecoin-core/src/wallet/keystore.rs (or src/wallet.rs)

pub trait OperatorKeystore {
    /// Returns the node operator's keypair — used for block production
    /// (PoW coinbase), fee collection, and (Stage 7) consensus message
    /// signing.
    fn operator_keypair(&self) -> &Keypair;
}

pub trait AgentKeystore {
    /// Returns an agent keypair by HD path. Available to MCP handlers,
    /// ACP handlers, and agent JSON-RPC methods.
    fn agent_keypair(&self, path: &DerivationPath) -> Result<Keypair>;
}
```

**Compile-time enforcement:** the two traits are separate types; there is no
shared trait object that exposes both. MCP handlers (`crates/strangecoin-mcp`)
and ACP handlers (`crates/strangecoin-net::acp`) take only `AgentKeystore` as
a dependency — they cannot access `OperatorKeystore` even via unsafe casts
(enforced by `cargo clippy` lint or type-system review).

### 3.2. Session keys (optional pattern)

An agent MAY derive a short-TTL session keypair for scoped operations:

```
Session keypair:
  - HD path: m/44'/1234'/{agent_id}'/1/{session_id}
  - TTL: configurable, default 1 hour (`agent.session_ttl_sec`)
  - Scope: signed by master agent key, scoped to specific contract
    addresses + method selectors + max value
```

The session key is validated by an on-chain WASM **policy wallet** contract
(Stage 1.5 WASM contract, deployed in Stage 4). The policy wallet checks
the master signature, scope, and TTL before accepting the session key's
signature.

**Use case:** an agent runtime wants to delegate limited authority to a
sandboxed tool runner (e.g., an LLM-tool that executes WASM contracts). The
session key limits blast radius — even if compromised, the attacker can only
call scoped methods up to the max value, until TTL expires.

### 3.3. Keystore file format

Operator and agent keys are stored in the same AES-256-GCM + PBKDF2 keystore
format (Stage 0) but in separate files:

- `<data_dir>/keystore/operator.json` — operator keypair (encrypted)
- `<data_dir>/keystore/agents/{agent_id}.json` — per-agent master keypair
  (encrypted)
- `<data_dir>/keystore/agents/{agent_id}/sessions/{session_id}.json` —
  session keypair (encrypted, short-TTL)

---

## 4. Transaction patterns

### 4.1. Standard transfer

Same as human wallets: a `transfer` tx signed by the agent's EOA keypair.
Tx type, gas, nonce — all identical to Stage 0/1 baseline.

### 4.2. Batched transactions (Stage 4)

One signature, N contract calls — implemented as a WASM contract
`BatchExecutor`:

```
BatchExecutor.execute(calldata_batch: bytes, signature: [u8;64]) → [result; N]

  calldata_batch = canonical serialization of N (target_address, method_selector, args) tuples
  signature = secp256k1 over calldata_batch (signed by agent EOA)

  For each (target, method, args):
    result[i] = CALL(target, method, args)  // reverts on failure
  Return [result; N]
```

The batch tx appears on-chain as a single `call` to `BatchExecutor`'s
address. Gas is the sum of N internal calls (plus batch overhead). Nonces:
one on-chain nonce consumed (the batch tx's nonce).

Surfaced in JSON-RPC as `agent_signAndSubmitBatch` (see `agent_*` spec
below) and in MCP as a helper that wraps `submit_tx` for the batch contract.

### 4.3. Sponsored transactions (Stage 5 live, ADR-0032)

A paymaster contract pays gas for an agent tx (e.g., a zero-balance agent).
Pattern:

```
1. Agent signs intended action (e.g., "transfer 100 SC to B") — signature_agent
2. Paymaster signs sponsorship ("I'll pay gas for tx X") — signature_paymaster
3. Sponsor tx submitted: paymaster is the gas-payer, agent's action is the
   payload, both signatures verified by Paymaster contract
```

**Stage 5 (S5-core-P06, ADR-0032):** `agent_sponsorTx` is live on the opt-in
`AgentApiServer` (`:9002`, and `:8545` when `agent_enabled`). Request carries
`session_id`, `unsigned_tx`, `paymaster_address` plus optional `agent_id`,
`method`, `gas`; response is `{user_op_hash, sponsorship_id, status}`. A
successful sponsorship produces a live `sponsor_tx` activity row (V-64); a
node without the live surface still answers `-32601`, which the SDKs map to
typed `NotAvailable`. Typed rejects: `-32020 QuotaExceeded`, `-32021
PaymasterInsolvent`, `-32022 PolicyDenied`. Batched transfers (§4.2) remain a
valid alternative and are unchanged.

---

## 5. Agent JSON-RPC namespace (`agent_*`)

Stage 4 extends the JSON-RPC surface with these methods (alongside `eth_*`
and `sc_*`). The live listener is `AgentApiServer` (loopback `:9002`, opt-in
`[rpc] agent_enabled`); implementation lives in
`crates/strangecoin-api/src/methods.rs` (AI-P04 registry, AI-P06 live wiring).
AI-P06 additionally registers four management methods (`agent_getSessionInfo`,
`agent_closeSession`, `agent_getBatchStatus`, `agent_getBatchReceipts`) and
replaced the faked sponsorship trio with typed paymaster methods — 14
methods, plus AI-P09's `agent_acpSend` = 15 total, all sourced from injected
data. S5-core-P06 / ADR-0032 turns the four sponsor methods live **without new
method names** (the SDK/console closeout tracked here); their live RPC and
paymaster contract are owned by the node prompts.

| Method | Status | Description |
|--------|--------|-------------|
| `agent_getSession` | full | Open a session with agent keypair auth; returns `session_id` |
| `agent_signAndSubmitBatch` | full | Submit N unsigned txs as one batch; returns `[txid; N]` |
| `agent_sponsorTx` | full (S5-core-P06) | Live paymaster sponsorship; returns `{user_op_hash, sponsorship_id, status}` |
| `agent_sponsorTransaction` | full (S5-core-P06) | Sponsor a pre-shaped transaction/UserOp (same typed error surface) |
| `agent_getSponsorships` | full (S5-core-P06) | Query sponsorship records for a session/agent |
| `agent_revokeSponsorship` | full (S5-core-P06) | Revoke an unexecuted sponsorship |
| `agent_estimateTaskCost` | full | Estimate gas + ACP escrow cost for a task spec |
| `agent_getActivity` | full | Query recent agent activity (transfers, batches, ACP, live sponsor txs) |
| `agent_acpSend` | full (AI-P09) | Relay a signed ACP wire frame through the agent's trusted local node (`:9002` and `:8545`) |

### 5.1. `agent_getSession`

```json
// Request
{
  "method": "agent_getSession",
  "params": {
    "agent_pubkey": "02...33_bytes_compressed_secp256k1_hex",
    "challenge_id": "blake3-of-challenge (step 2 only)",
    "challenge_signature": "65_bytes_compact_plus_recovery_hex (step 2 only)"
  }
}

// Step 1 response (unauthenticated)
{ "challenge_id": "...", "challenge": "...", "status": "challenge_issued" }
// Step 2 response
{ "session_id": "agent_<blake3(pubkey|challenge|height)>",
  "expires_at_height": 3700, "status": "opened" }
```

- AI-P06 implements the two steps inside `agent_getSession` (no separate
  `agent_getChallenge` method). The 32-byte challenge is an auth-edge random
  value, single-use, height-TTL and mirrored into the node's RocksDB `meta` CF;
  the client returns a 65-byte recoverable signature (compact 64 + recovery
  id). The server recovers the pubkey and requires exact equality.
- `session_id` is derived from `(pubkey, challenge, height)` — deterministic
  for one auth exchange, never a random u128. TTL is **height-based**
  (`[rpc] agent_ttl_blocks`, default 3600) and persisted in `meta` CF; there
  is no wall-clock field in any session response.
- Session scope defaults to read/account, submit/batch, activity, sessions
  and sponsor permissions; the sponsor methods are live since S5-core-P06,
  rate/quota/floor-limited (V-64), and `-32601` only applies to a node that
  does not expose the `agent_*` surface at all.

### 5.2. `agent_signAndSubmitBatch`

```json
// Request
{
  "method": "agent_signAndSubmitBatch",
  "params": {
    "session_id": "0x...16_bytes_hex...",
    "txs": [
      {"type": "transfer", "to": "rsc1...", "amount": "100"},
      {"type": "call", "to": "rsc1...", "method": "doSomething", "args": [...]},
      {"type": "transfer", "to": "rsc1...", "amount": "50"}
    ]
  }
}

// Response
{
  "txids": ["0x...", "0x...", "0x..."],
  "batch_txid": "0x...",
  "status": "queued"
}
```

- Server constructs `BatchExecutor.execute(calldata_batch, signature)` tx,
  signs with session-scoped subkey (derived from agent master key via HD
  path `m/44'/1234'/{agent_id}'/1/{session_id}`).
- One on-chain tx (`batch_txid`), N internal calls (`txids` derived via
  `txid = blake3(batch_tx || index)`).
- Returns immediately with `status: "queued"`; client polls `eth_getTransactionByHash` for confirmation.

### 5.3. `agent_sponsorTx` (live since S5-core-P06)

```json
// Request
{
  "method": "agent_sponsorTx",
  "params": {
    "session_id": "0x...",
    "unsigned_tx": {...},
    "paymaster_address": "rsc1...",
    "agent_id": "02...",       // optional
    "method": "doSomething",   // optional
    "gas": "0x5208"            // optional
  }
}

// Response
{
  "user_op_hash": "0x...",
  "sponsorship_id": "sp-...",
  "status": "sponsored"
}

// Typed rejects: -32020 QuotaExceeded, -32021 PaymasterInsolvent,
// -32022 PolicyDenied; -32601 only when the node has no agent_* surface.
```

`agent_sponsorTransaction`, `agent_getSponsorships` and
`agent_revokeSponsorship` share the same session-auth and typed-error surface.
A successful call emits a live `sponsor_tx` row to the indexer (§6); no row is
fabricated on a reject.

### 5.4. `agent_estimateTaskCost`

```json
// Request
{
  "method": "agent_estimateTaskCost",
  "params": {
    "session_id": "0x...",
    "task_spec": {
      "type": "acp_task",
      "agent_b": "rsc1...",
      "amount": "50",
      "deadline_blocks": 1000
    }
  }
}

// Response
{
  "gas_units": 125000,
  "fee_sc": "0.00125",
  "acp_escrow_cost_sc": "0.00075",
  "total_sc": "0.052",
  "base_fee_per_gas": 448,
  "suggested_tip_per_gas": 12,
  "fee_market_active": true,
  "escrow_cost_mode": "2x_empty_call_proxy",
  "gas_estimate": 125000,
  "base_fee": 448,
  "suggested_tip": 12,
  "escrow_cost": "0.00075",
  "sponsor_quote": {
    "available": true, "contract": "sc1paymaster", "agent": "rsc1...",
    "deposit": "100000", "floor": 1000, "quota_used": 0,
    "quota_limit": 10, "window": 0, "max_gas_per_op": 500000,
    "verdict": "ok"
  },
  "fee_quote": {
    "gas_units": 125000, "base_fee_per_gas": 448,
    "suggested_tip_per_gas": 12, "escrow_cost_sc": "0.00075",
    "height": 42, "deadline_height": 106
  }
}
```

- `gas_units` / `gas_estimate` — estimated gas for the task's on-chain
  component: the fixed consensus `TRANSFER_GAS_COST` (21 000) for `type:
  "transfer"` (BF-S5-001, matching MCP `estimate_fee` and ADR-0039), or a
  discarded VM dry-run for `call` / `acp_task`; the short name is an alias
  (S5-acp-P02, back-compatible).
- `fee_sc` — gas × real EIP-1559 unit price (`base_fee_per_gas` + median
  `suggested_tip_per_gas` from the committed tip; S5-core-P03). `0` before
  SCIP-3 activates; the fixed Stage 4 price constant is removed.
- `acp_escrow_cost_sc` / `escrow_cost` — gas × unit price for the 2×
  EscrowVault reservation (FBP in ADR-0028 Amendment H); `escrow_cost_mode`
  is `"2x_empty_call_proxy"` to make that proxy explicit (BF-S5-011). A real
  `deposit`+`release` calldata dry-run is deferred to Stage 6; `escrow_cost` is
  `"0"` when `escrow_available` is `false`.
- `total_sc` — `amount` + `fee_sc` + `acp_escrow_cost_sc`.
- `sponsor_quote` — read-only verdict from the live paymaster policy snapshot
  (deposit, floor, height-window quota, allowed methods, max gas); never
  consumes quota; `available: false` + `verdict: "unavailable"` when
  `[paymaster]` is not enabled. Parity with MCP `paymaster_quote` facts.
- `fee_quote` — absolute `deadline_height = height + 64` (height-based, no wall
  clock), attached to `ACP_NEGOTIATE.quote.fee_quote` when an agent makes an
  offer. Parity with MCP `estimate_fee` on the shared unit price and, for
  transfer tasks, on `gas_units` / `fee_sc` (BF-S5-001). The deadline is
  **enforced** by `AcpHandler` at NEGOTIATE/TASK admission: `tip_height >
  deadline_height` rejects with typed `QuoteExpired` + −0.1 peer score
  (`docs/spec/acp_messages.md` §5.1, BF-S5-006), so a stale quote cannot be
  accepted at an old `base_fee_per_gas` after the offer window.

### 5.5. `agent_getActivity`

```json
// Request
{
  "method": "agent_getActivity",
  "params": {
    "agent_id": "rsc1... or 33-byte agent pubkey hex",
    "counterparty": "rsc1...",
    "from_height": 100,
    "to_height": 200,
    "limit": 50
  }
}

// Response
{
  "activities": [
    {"id": "...", "height": 187, "seq": 0, "kind": "batch",
     "agent_id": "rsc1...", "counterparty": "", "txid": "...", "details": {...}}
  ],
  "total_count": 1,
  "has_more": false
}
```

- Delegates to the Stage 4 indexer via `ActivityIndex`; the node passes
  `IndexerActivityClient` when `[indexer]` is enabled. Without it the method
  returns a typed `IndexerUnavailable` error (`-32017`) — never fixture rows.
- `from_height`/`to_height` — height-based pagination; rows sort
  `(height desc, id asc)`. The spec's old `time_range`/`timestamp` fields are
  intentionally **not** served: the index stores block heights, not wall-clock
  values (determinism checklist).
- `limit` — max items per call (default 50, clamped to 1..=100). BF-S4-P07:
  the method fetches `limit + 1` rows and derives `has_more` from the extra
  row; `total_count` is the real count of matching index rows
  (`ActivityIndex::count`), never the page length.

### 5.5a. `agent_getBalance` (BF-S4-P07)

```json
{"address": "rsc1...", "balance": "1000", "pending": "950",
 "pending_available": true, "pending_note": null, "currency": "STR"}
```

`pending` is the confirmed balance adjusted by pending mempool sends and
receipts (same accumulator as `McpBackend::pending_balance`). A backend with no
mempool view returns `pending: null`, `pending_available: false` and
`pending_note: "unsupported_until_stage_5"` — a fabricated `"0"` is never
presented as a mempool reading.

### 5.6. `agent_acpSend` (AI-P09)

```json
{"method":"agent_acpSend","params":{"frame":"0e7b..."}}
```

`frame` is the exact `AcpEnvelope::encode_wire()` byte string (≤64 KiB,
hex). The bearer token (`Authorization: Bearer <SessionToken>`) must carry
`SubmitTransaction` or `ManageBatches`. The node decodes the frame and feeds
it to its trusted `AcpHandler` — the identical pipeline as direct P2P
(signature, party, write-ahead nonce #25, escrow #24, AI-P08 lifecycle), so
direct-vs-relay produce the same on-chain outcome. Response:
`{status:"accepted", kind, sender_agent_id, escrow_txid}`. This method is
served on **both** `:9002` and `:8545`; codes `-32048..-32051` are typed
fail-closed. The agent's own node is trusted; this is not third-peer gossip
relay (Stage 5+ research, ADR-0034).

---

## 6. Off-chain agent registry

There is no on-chain agent registry. Agents that want a public directory
(e.g., for reputation, capability advertisement) use the Stage 4 indexer:

- **Indexer indexes agent activity** — transfers, batched txs, ACP messages
  (NEGOTIATE/TASK/SETTLE/REVOKE), and **live** sponsor txs produced after a
  successful S5-core-P06 sponsorship (`sponsor_tx` kind). Queryable via
  GraphQL (Stage 4 indexer API) or via `agent_getActivity` JSON-RPC method;
  no sponsor row is fabricated for a rejected/absent paymaster.
- **Reputation systems are third-party.** Anyone can run an indexer that
  scores agents (e.g., "completed 100 ACP tasks on time"). Strangecoin
  ships no canonical reputation system.
- **Agent discovery is out of scope.** Agents find each other via
  out-of-band channels (off-chain directories, marketplaces, direct
  configuration). ACP negotiates once peers are connected.

---

## 7. Agent SDK

Stage 4 ships SDKs in three languages (per `AI-P05`):

- **Rust (canonical)** — `crates/strangecoin-sdk/`. `AgentWallet` (HD
  sub-agent + rotating session paths, P02 keystore), `McpClient` (stdio +
  HTTP+SSE with signed-envelope verification), `AcpClient` (signed ACP
   envelopes + injected `AcpWire` or `agent_acpSend` relay; client-side
   lifecycle mirror of AI-P08),   `AgentClient` (thin `agent_*` wrapper;
  AI-P06 wires the live listener — `RpcClient::call_with_bearer` supplies the
  session token for write methods, and `get_activity` parses the
  `{activities, ...}` response). S5-core-P06 adds live sponsor helpers
  (`sponsor_tx`, `sponsor_transaction`, `get_sponsorships`,
  `revoke_sponsorship`) with typed `-32020/-32021/-32022` errors; a genuine
  `-32601` still maps to `NotAvailable`.
- **TypeScript** — `sdk/typescript/`, types generated from Rust with
  `ts-rs =12.0.1` and committed; npm install needs no Rust toolchain. MCP and
  ACP relay transports are injected and fail closed when unavailable.
  `RpcClient` exposes `sponsorTx` / `sponsorTransaction` / `getSponsorships` /
  `revokeSponsorship` with the same typed errors (S5-core-P06).
- **Python** — `sdk/python/`, pure stdlib over JSON-RPC (no `pyo3` in Stage
  4). LangChain/AutoGen/CrewAI tool wrappers import lazily and report
  `FrameworkNotInstalled` honestly. `RpcClient.sponsor_tx` and
  `AcpClient.sponsored_tx` are live wrappers (S5-core-P06); typed paymaster
  errors are deterministic mock round-trips in `sdk/python/tests/test_sdk.py`
  (locally verified), while the TypeScript `npm test` leg is CI-only on this
  host (no Node.js).

ADR-0028 Amendment B records these choices; the earlier `pyo3` plan in this
section is superseded. Cookbook examples live in
`examples/agent_cookbook/{rust,typescript,python}/`.

---

## 8. Threat mitigations (V-43..V-48, V-64)

| Vector | Mitigation | Spec section |
|--------|------------|--------------|
| V-43 MCP tool poisoning | Output determinism (#23); responses signed by node_id Ed25519 | `mcp_server.md` § Determinism, § Response signing |
| V-44 ACP spam | Stage 2 token-bucket reuse, per-message-type sub-buckets; relayed frames also pay the API per-session bucket (AI-P09) | `acp_messages.md` § Rate limit; `rpc_api.md` §5 |
| V-45 ACP escrow fraud | Escrow txid verification (#24); peer ban on violation | `acp_messages.md` § Escrow verification |
| V-46 Agent key theft via MCP stdio pipe | Stdio local-only; HTTP+SSE requires Noise-XX; key isolation (#26 — `AgentKeystore` only) | This spec §3.1; `mcp_server.md` § Auth |
| V-47 UI accessibility regression | WCAG AA CI gate (#27); axe-core audit per screen | `ui_professional.md` § Accessibility |
| V-48 Sponsor paymaster DoS | **Mitigated (S5-core-P06)**: per-session token-bucket rate limit + per-agent quota + paymaster solvency floor before admission; typed `-32020/-32021/-32022` rejects, no fabricated sponsor row | This spec §4.3/§5.3; `ADR-0032`; `docs/stage5/THREAT_MODEL_STAGE5.md` (V-64) |

---

## 9. Anti-goals (carry from ARCHITECT.md §19.7)

These are explicitly **not** in scope:

- On-chain agent registry (consensus-breaking; agent = any EOA).
- Custom LLM-plugin protocol per vendor (MCP is the standard).
- ACP over plain TCP (Noise is required).
- Changing EOA curve for agents (secp256k1 preserved).
- Wallet-DRM / agent identity attestation (no lock-in).

---

## 10. References

- [ADR-0028](../ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md)
- [ADR-0029](../ADR/0029-mcp-server.md) + [docs/spec/mcp_server.md](mcp_server.md)
- [ADR-0030](../ADR/0030-acp-agent-communication-protocol.md) + [docs/spec/acp_messages.md](acp_messages.md)
- [ADR-0031](../ADR/0031-professional-ui-replacement.md) + [docs/spec/ui_professional.md](ui_professional.md)
- [ARCHITECT.md §19](../../analytics/ARCHITECT.md)
- [ROADMAP.md §«Этап 4»](../../analytics/ROADMAP.md)
- [prompt-stage3.md §8..§14](../../analytics/prompt-stage3.md)
- [BACKLOG.md](../../analytics/BACKLOG.md)
- [BIP-44](https://github.com/bitcoin/bips/blob/master/bip-0044.mediawiki) — HD wallets
- [SLIP-44](https://github.com/satoshilabs/slips/blob/master/slip-0044.md) — coin_type registry
- [MCP](https://modelcontextprotocol.io) — Model Context Protocol
