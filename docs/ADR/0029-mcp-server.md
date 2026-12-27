# ADR-0029: MCP (Model Context Protocol) Server

## Status

Accepted (2026-11-18) — design ratified together with the land of the MCP
server scaffold in commit `[S4-AI-P02]` (`crates/strangecoin-mcp/`: 7 tools,
4 resources, stdio + HTTP+SSE transports, deterministic signed output,
`mcp-cli` round-trip). Production hardening (determinism audit, pagination,
EventBus subscriptions, write-tool session auth, V-44 rate limit) ratified
as amendment 13 with `[AI-P07]` (2026-12-05). The Stage 5 economy toolset
(fee/UserOp/paymaster) was ratified as amendment 15 with `[S5-mcp-P01]`
(2026-12-20), before its code land. The spec-version upgrade decision
(2025-03-26 streamable HTTP, opt-in) was ratified as amendment 16 with
`[S5-mcp-P02]` (2026-12-20), before its code land. Originally Proposed (2026-11-04); the
acceptance gate (scaffold land) closed with that commit.
Implementation-level deviations from the original text are recorded in
[Implementation amendments](#implementation-amendments-ai-p02--ai-p07-land) below.

## Context

The Model Context Protocol (MCP, [modelcontextprotocol.io](https://modelcontextprotocol.io),
spec version 2024-11-05) is Anthropic's open standard for connecting LLMs to
external tools, resources, and prompts. It is a JSON-RPC 2.0 protocol with
three primitives:

- **Tools** — callable functions the LLM can invoke (with arguments, returns
  structured output).
- **Resources** — read-only URIs the LLM can read (text or binary content).
- **Prompts** — reusable prompt templates (optional; deferred for Stage 4).

MCP is supported by Claude (native), GPT (via MCP-bridge), Gemini, and
open-weight LLMs via `mcp-cli`. An MCP server can be exposed over **stdio**
(local, for LLM IDE plugins like Claude Code, Cursor) or **HTTP+SSE** (remote,
for cloud agents).

Strangecoin today exposes its state via two channels: a JSON-RPC surface
(`src/api/`, currently minimal — Stage 4 extends it with `eth_*` + `agent_*`)
and the `NodeEvent` bus (Stage 1, internal). Neither is MCP-compatible — an
LLM consumer would need a custom wrapper to call `eth_getBlockByNumber` and
parse the response into a tool-call result.

The forces in tension:

1. **LLM ecosystem interop vs. minimal scope.** Shipping an MCP server makes
   Strangecoin immediately usable by any MCP-capable LLM without per-vendor
   plugins. But it adds a new crate, a new transport, and a new spec to track.
2. **stdio vs. HTTP+SSE.** stdio is local-only (relies on process isolation
   for security) — perfect for IDE plugins. HTTP+SSE is remote-capable but
   requires authentication. Both are needed for different use cases.
3. **Output determinism.** MCP tool output must be deterministic across nodes
   (invariant #23) — same `get_block(h)` returns byte-identical JSON on every
   node. This rules out including local time, peer state, or random values in
   tool output.
4. **Tool poisoning threat (V-43).** A malicious MCP server could feed false
   state to an LLM. Mitigation: responses are signed by the node's Ed25519
   `node_id` key (Stage 2), client verifies.

## Decision

**We will implement an MCP server in a new crate
`crates/strangecoin-mcp/`, exposing Strangecoin chain state as 7 tools and 4
resources over two transports (stdio + HTTP+SSE), with deterministic output
and signed responses.**

### Tools (7)

| Tool | Signature | Description | Pure function of |
|------|-----------|-------------|------------------|
| `get_block` | `(height: u64 \| hash: [u8;32]) → BlockJSON` | Get a block by height or hash | chain state (blocks CF) |
| `get_balance` | `(address: bech32) → { confirmed: u64, pending: u64 }` | Get confirmed + pending balance | chain state (state CF + mempool) |
| `get_nonce` | `(address: bech32) → u64` | Get account nonce | chain state (state CF) |
| `submit_tx` | `(signed_tx_bytes: bytes) → { txid: [u8;32], status: "queued" \| "rejected", reason?: string }` | Submit a signed transaction to mempool | side-effecting; returns txid (deterministic from tx bytes) |
| `call_contract` | `(address: bech32, method: string, args: array) → { result: bytes, gas_used: u64, logs: array }` | Read-only contract call (eth_call equivalent) | chain state (contract_storage CF + VM) |
| `estimate_fee` | `(tx: UnsignedTxJSON) → { gas_units: u64, fee_sc: u64 }` | Estimate gas + fee for a tx (Stage 4 fixed gas price; Stage 5 EIP-1559) | chain state (gas estimator) |
| `subscribe_events` | `(filter: EventFilter) → SSE stream of EventJSON` | Subscribe to chain events (BlockApplied, TxConfirmed, EventLog) | live event bus (Stage 1); SSE stream (non-deterministic timing, deterministic content per event) |

### Resources (4)

| Resource URI | Content | Description |
|--------------|---------|-------------|
| `chain://tip` | BlockHeaderJSON | Latest block header |
| `chain://block/{height_or_hash}` | BlockJSON | Full block by height or hash |
| `chain://tx/{txid}` | TxWithReceiptJSON | Transaction + receipt |
| `chain://contract/{address}` | ContractInfoJSON | Contract code (WASM bytes, base64) + storage root + ABI |

### Transports

1. **stdio** (default, local-only, no auth). The MCP server reads JSON-RPC 2.0
   requests from stdin (newline-delimited) and writes responses to stdout.
   Security relies on process isolation — the LLM runtime spawns the Strangecoin
   node as a child process with restricted capabilities. Suitable for IDE
   plugins (Claude Code, Cursor).

2. **HTTP+SSE** (remote-capable, requires auth). The MCP server runs as an HTTP
   endpoint (`POST /mcp` for JSON-RPC requests, `GET /mcp/events` for SSE
   stream). Authentication reuses the Stage 2 Noise-XX handshake (ADR-0020):
   the agent presents its `node_id` (or an ephemeral key derived from its
   agent keypair per ADR-0028), the node responds with Noise-XX, the transport
   is then encrypted with ChaCha20-Poly1305.

### Output determinism (invariant #23)

Every tool output (except `subscribe_events` stream content, which is
event-driven) is a pure function of chain state:

- No `SystemTime::now()` calls in tool handlers.
- No random values.
- No peer state (peer list, sync status — these are operator-only, exposed in
  UI dashboard UI-P04, not in MCP).
- Same `get_block(h)` returns byte-identical JSON on every node at the same
  chain height.

Enforced by:

- Pure-core reuse: MCP handler is a thin shell over `strangecoin-core` types
  (`Block`, `AccountState`, `Transaction`, `Receipt`). Serialization is
  canonical (sorted keys, deterministic byte order).
- CI fuzz target `mcp_determinism`: N=3 nodes started from the same snapshot,
  `get_block(h)` called on each, responses byte-compared.
- `cargo test -p strangecoin-mcp --features determinism-fuzz` is a CI gate.

### Response signing (V-43 mitigation)

Every MCP response carries a `signature: Ed25519(node_id, canonical_json(response))`
field. The client verifies the signature against the node's advertised `node_id`
(Stage 2 `HELLO` message). Unsigned responses are rejected by spec-compliant
clients. This mitigates the V-43 threat (MCP tool poisoning) — a MitM cannot
forge responses without the node's Ed25519 key.

### MCP spec compliance

The server implements the MCP lifecycle:

- `initialize` → server responds with capabilities (tools, resources, prompts)
- `initialized` → client confirms
- `tools/list` → server returns tool schemas (JSON)
- `tools/call` → server invokes tool, returns result
- `resources/list` → server returns resource URIs
- `resources/read` → server returns resource content
- `notifications/*` → for `subscribe_events` SSE stream

Reference client `mcp-cli` is used for round-trip compatibility testing
(`tests/mcp_server.rs::mcp_cli_reference_compat`).

### Crate structure

```
crates/strangecoin-mcp/
├── Cargo.toml           # strangecoin-mcp = "0.1.0", features = ["stdio", "http-sse"]
├── src/
│   ├── lib.rs           # McpBackend trait, McpServer (JSON-RPC 2.0 handler)
│   ├── stdio.rs         # stdio transport
│   ├── http_sse.rs      # HTTP+SSE transport
│   ├── auth.rs          # Noise-XX reuse from strangecoin-net::noise
│   ├── tools/
│   │   ├── get_block.rs
│   │   ├── get_balance.rs
│   │   ├── get_nonce.rs
│   │   ├── submit_tx.rs
│   │   ├── call_contract.rs
│   │   ├── estimate_fee.rs
│   │   └── subscribe_events.rs
│   └── resources/
│       ├── tip.rs
│       ├── block.rs
│       ├── tx.rs
│       └── contract.rs
└── tests/
    └── mcp_server.rs    # round-trip + determinism + signature tests
```

### Pin policy

- `snow` (Noise-XX) — pinned `=x.y.z` (Stage 2 precedent, ADR-0020).
  *Resolved:* `strangecoin-mcp` never names `snow` directly — Noise goes
  through `strangecoin-net`, which pins `snow = "=0.10.0"`; the pin is
  inherited transitively (see amendments).
- `serde_json` — pinned (Stage 3 storage precedent, ADR-0024).
  *Resolved:* `=1.0.154` (Cargo.lock resolution, 2026-11-18).
  *Amendment 2026-12-07:* bumped to `=1.0.157` for RUSTSEC-2026-0649
  (RawValue validation skip) and RUSTSEC-2026-0650 (stack overflow on
  untrusted input); patch-level change within the same 1.0.x pin, applied
  across all exact-pinned RPC/SDK/wallet/indexer crates.
- `axum` or `hyper` (HTTP+SSE server) — pinned `=x.y.z`.
  *Resolved:* `axum = "=0.8.9"` (2026-11-18); test-only `tower = "=0.5.3"`,
  `http-body-util = "=0.1.5"`.
- MCP spec version — originally pinned to 2024-11-05; amendment 16 ratifies
  an opt-in upgrade to the 2025-03-26 revision (streamable HTTP), keeping the
  2024-11-05 transport as the default (see amendment 16).

### Implementation amendments (AI-P02 + AI-P07 land)

Deviations from the original (2026-11-04) text, recorded per FBP:

1. **`snow` not a direct dependency.** The handshake/crypto surface is
   reached through `strangecoin_net::{NoiseHandshake, NoiseTransport,
   NodeKeypair}` (ADR-0020 reuse); `snow = "=0.10.0"` is inherited from
   strangecoin-net's pin instead of being listed twice.
2. **`McpNode` not needed.** The trait impl is
   `impl McpBackend for BlockchainFacade` in the root crate
   (`src/blockchain/mcp_backend.rs`, feature `mcp`) — the exact strangler
   pattern of `impl BlockchainView for BlockchainFacade` (S2-P06).
3. **Integration tests live in root `tests/mcp_server.rs`**, not
   `crates/strangecoin-mcp/tests/` as the crate-structure diagram below
   shows: facade-based tests cannot live in the mcp crate (a dev-dependency
   on the root crate would invert the dependency direction). The crate's own
   `tests/determinism.rs` (feature `determinism-fuzz`) holds the
   mock-backend cross-check instead.
4. **`call_contract` accepts raw calldata / 4-byte selectors only.** ABI
   method names cannot be encoded because the node never persists ABIs
   (pre-existing gap: `WasmiExecutor::insert_abi` has no production call
   site); the spec §2.5 `method` field is therefore selector-hex (or the
   raw `calldata` override added to the schema). The frame runs with
   `read_only: true` (spec: staticcall semantics); `caller = callee` since
   the schema carries no `from`.
5. **`estimate_fee` → `fee_sc = gas_units × 0`.** Stage 4 has no fee market
   (`fee_market.rs` is a Stage 5 TODO; constructors default `fee = 0`), so
   the fixed gas price constant is 0 and the gas estimate is the useful
   half. `type=create` reports `BLOCK_GAS_LIMIT` as an upper bound (the
   schema carries no deploy code to dry-run).
6. **`TxConfirmed`/`EventLog` are derived events.** The root `NodeEvent`
   bus carries only `BlockApplied`; the backend derives tx confirmations
   from the applied block's transactions and event logs from
   `tip_receipts()` while the block is the tip. Receipts exist only for the
   tip block (ADR-0024 has no receipts CF) — `chain://tx/{txid}` reports
   `receipt: null` for older transactions with the confirmed `height`.
7. **`--mcp-data-dir <path>` CLI flag** (overrides `storage.path` +
   `data_dir`) — testability hook for the `mcp-cli` round-trip; spec §4.1
   spawn example unchanged.
8. **HTTP wire = Noise-XX over HTTP POSTs.** `POST /mcp/handshake`
   carries the three XX messages as base64 bodies; `POST /mcp` bodies are
   base64 `encrypt_frame` ciphertext under `X-Mcp-Session`. Consequences:
   one in-flight request per session (strict Noise nonce ordering), a
   *second* session for `GET /mcp/events` (POST responses and SSE events
   would otherwise interleave on one send-nonce sequence), and **standard
   MCP HTTP clients cannot connect** — stdio is the interop transport, as
   the Alternatives section already assumed. Every SSE `data:` line is an
   encrypted, signed notification.
9. **`subscribe_events` is transport-split.** stdio: ack + server-pushed
   `notifications/strangecoin/event` lines. HTTP+SSE: ack pointing at
   `/mcp/events`; the filter travels as `?types=&addresses=&event_sigs=`
   query params (a filter passed in the tool arguments applies on stdio).
10. **`resources/templates/list` is served** (same four URIs) as an
    extra MCP primitive, and each tool entry carries `outputSchema` — both
    are supersets of the 2024-11-05 wire shape.
11. **`mcp-cli` round-trip is env-gated** (`STRANGECOIN_MCP_CLI_TEST=1`,
    needs `uvx` + network for the package download); the same wire sequence
    runs always-on in `mcp_lifecycle_mcp_cli_sequence`.
12. **Numbering note.** References to invariant **#23** (MCP output
    determinism) and threat **V-43** (MCP tool poisoning) use the
    `ARCHITECT.md` §19.5/§19.6 extension numbering — distinct from the
    Stage 3 `docs/stage3/INVARIANTS_ENFORCED.md` #23 (schema-version guard)
    and `THREAT_MODEL.md` V-43 (snapshot forging).
13. **AI-P07 production hardening** — decisions, in order of the hardening
    prompt (`analytics/prompt-stage4.md` §AI-P07):
    - **Determinism audit.** All tool/resource outputs remain pure functions
      of chain state: no `SystemTime::now()`, RNG, or peer jitter on output
      paths. `BlockHeader.timestamp` is consensus state, not wall clock, and
      stays. A clock enters only at the rate-limit edge (`try_consume_at`;
      exhaustion yields a typed `-32029` envelope by design); the only
      `Instant::now()` is the metrics timing edge.
      `crates/strangecoin-mcp/tests/determinism.rs` and the nightly
      `mcp_determinism` fuzz target gain paginated read arms; every response
      still verifies via `verify_envelope`.
    - **Pagination as a wire extension.** `resources/read` gains optional
      `cursor` (transaction index for `chain://block/{h}`) + `limit` params
      and returns `nextCursor` in `contents`; `subscribe_events` gains
      `from_height`/`limit` for a bounded height-keyed history replay with an
      opaque sequence-token cursor. This is a documented superset of MCP
      `2024-11-05` (precedent: amendment 10's `outputSchema`). `[mcp] max_page`
      (default 64) bounds every page; oversize outputs produce typed
      `TooLarge` errors instead of unbounded allocation. The prompt's literal
      "height cursor" is an FBP: one height cannot index both a block's tx
      list and a derived-event stream; `from_height` remains the height anchor
      for history.
    - **Write-tool auth is fail-closed on every transport.** `submit_tx`
      (and any future state-changing call) requires a session token in the
      tool arguments; stdio is no exception — its process-trust model covers
      transport access, not authority to mutate mempool state. `call_contract`
      stays anonymous because this node implements it as a `read_only: true`
      staticcall (spec §2.5); if a state-changing mode is added, it must use the
      same seam. The MCP crate
      cannot depend on `strangecoin-api` (that crate already depends on MCP —
      dependency cycle), so authorization crosses a neutral
      `SessionAuthorizer` seam implemented by a root adapter over the AI-P06
      `AgentSessionManager`/`MetaSessionStore`/height clock. Absence of an
      authorizer (or missing/invalid/expired token) → typed `Rejected`, never
      a silent allow.
    - **V-44 rate limit.** A small MCP-owned pure token bucket
      (`try_consume_at(key, now_ms)`, clock injected at the edge) limits
      anonymous read tools per session (HTTP) or per transport (stdio). It
      intentionally mirrors `strangecoin-api/src/rate_limit.rs` rather than
      importing `strangecoin-net`'s peer-keyed limiter: MCP sessions are
      string IDs, and importing the API crate would create the cycle above.
      Exhaustion → typed `RateLimited` (-32029).
    - **EventBus subscription framing.** `subscribe_events` remains live
      (backend `NodeEvent::BlockApplied` → derived `McpEvent`s) but frames
      are folded into batches of at most 64 events; a slow consumer is never
      allowed to block consensus — `try_send` drops the frame and emits a
      `notifications/strangecoin/resubscribe` hint carrying `from_height`.
      The height-keyed bounded history ring buffer makes that hint replayable
      and deterministic.
    - **Threat-ID namespace.** This ADR/spec keep the ARCHITECT §19.6 IDs
      (V-43 = MCP poisoning, V-44 = ACP/MCP spam); `THREAT_MODEL.md` uses
      V-43/V-44 for Stage 3 snapshots. AI-P07 adds `V-MCP-01`/`V-MCP-02` rows
      and an explicit collision footnote rather than renumbering existing
      Stage 3 vectors.
    - **mcp-cli CI stays env-gated (FBP).** The reference-client round-trip
      still needs `uvx` (absent from `ci.yml`) plus a PyPI download; the
      always-on scripted `mcp_lifecycle_mcp_cli_sequence` covers the same
      wire ordering. Reason recorded in spec §9.1 instead of adding a
      network-dependent CI step.
    - **Amendment 14 (AI-P09, typed SDK catalog).** The crate registry
      (`tools::names()/schemas()`, `resources::list()/templates()`) is the
      single source of truth for the 7 tools and 4 resources; a committed
      generator (`strangecoin-sdk/examples/mcp_catalog_codegen.rs`, feature
      `codegen`) emits Rust/TS/Python catalog artifacts, and
      `tests/mcp_catalog_sync.rs` fails on drift. Manual name literals in SDK
      helper files are replaced by generated constants; the MCP wire protocol
      itself and spec version 2024-11-05 are unchanged.

15. **S5-mcp-P01 economy toolset** — agent-native fee/UserOp UX over the
    Stage 5 core economy (EIP-1559 `S5-core-P03`, AA `S5-core-P05`, paymaster
    `S5-core-P06`). Recorded BEFORE code per the amendment-first gate
    (`prompt-stage5.md` §3 #2). The MCP wire protocol and the pinned spec
    version 2024-11-05 are **unchanged**; the upgrade decision belongs to
    `S5-mcp-P02` (Amendment 16).
    - **Extended toolset (5 economy tools: 1 extended, 4 new).** `estimate_fee {to, data, gas_limit}`
      returns `{base_fee, suggested_tip, max_fee}` (existing output fields are
      retained for client compatibility); `fee_history {blocks, cursor, limit}`
      is paginated and mirrors `eth::fee_history` (cap `FEE_HISTORY_BLOCKS=16`,
      `max_page`, nearest-rank percentiles); `get_userop_status {hash}`;
      `paymaster_quote {agent, op}` reports deposit/floor/quota/policy verdict;
      `submit_userop` is a **write** tool. New resources: `chain://fees`,
      `chain://userop/{hash}`, `chain://paymaster/{addr}`.
    - **Strangler boundary.** `strangecoin-mcp` cannot depend on
      `strangecoin-api` (api → mcp dependency cycle), so UserOp/paymaster facts
      cross as neutral `McpBackend` methods (`user_op_view`,
      `paymaster_quote`, `submit_user_op`) implemented on `BlockchainFacade`
      in `src/blockchain/mcp_backend.rs`, with an optional paymaster policy
      snapshot (`PaymasterConfig` + `Arc<PaymasterQuota>`) injected at wiring
      only when `[paymaster] enabled`; unconfigured => typed unavailability,
      never fabricated data. Fee tools stay pure over the existing
      `tip_header()`/`block_by_height()` + `core::economics::fee_market`
      functions (same pattern as the current `estimate_fee`).
    - **Determinism (invariant #23).** All new outputs are pure functions of
      chain state: no `SystemTime`/RNG/peer state; fee forecasts are derived
      from the parent header by the fixed-point `fee_market` formula, never
      an "opinion". `paymaster_quote` uses the read-only `PaymasterQuota::used`
      and never calls `consume_quota`; quota windows and policy checks are the
      core pure functions. Byte-identical N=3 coverage and the fuzz
      `mcp_determinism` arm set are extended.
    - **Write auth fail-closed.** `submit_userop` requires `session_token` and
      reuses AI-P07's `SessionAuthorizer` seam with
      `SessionPermission::SubmitTransaction` (no new permission variant — no
      change to the root authorizer or API session enum); missing/invalid
      token or missing authorizer yields signed `Rejected` (`-32002`) on
      **every** transport, stdio included.
    - **FBP (explicit deviations).** (a) Parity compares **unit prices**
      (`base_fee_per_gas`/`suggested_tip_per_gas`) across `estimate_fee`,
      `agent_estimateTaskCost` and `eth_feeHistory`/`eth_gasPrice`; `active` is
      the consensus-version gate vs `unit_price > 0`. Originally the gas models
      differed (MCP transfer = `TRANSFER_GAS_COST` 21 000, agent transfer = 0),
      so total `fee_sc` equality was not asserted. **BF-S5-001 (post-tag fix):**
      `agent_estimateTaskCost` transfer now uses `TRANSFER_GAS_COST` = 21 000 as
      well, and `tests/mcp_server.rs` asserts `fee_sc == 21_000 × unit_price`
      for transfer; call/ACP-task gas still comes from a VM dry-run, so total
      `fee_sc` parity is asserted per task type, not universally. (b) There is no core
      `UserOpStatus` enum yet: `get_userop_status` derives a neutral
      `{pooled|included|rejected|not_found}` view from the pool/receipt reads;
      `bundled` is not distinguishable in P01 and is deferred to the lifecycle
      subscriptions of `S5-mcp-P02`. (c) `docs/spec/mcp_server.md` documents
      the new tool/resource schemas but keeps `Spec version: 1.3`; v1.4 is
      reserved for the spec-upgrade decision in P02. (d) The catalog
      "no manual literals" gate is an extended `mcp_catalog_sync` source scan
      (crate registries + generated files remain the single source of truth).

16. **S5-mcp-P02 spec upgrade + fee/UserOp subscriptions.** Recorded BEFORE
    code per the amendment-first gate (`prompt-stage5.md` §3 #2). Decision:
    **upgrade to the 2025-03-26 revision as an opt-in transport**, not a
    replacement. The 2024-11-05 pin stays the default for stdio and legacy
    HTTP+SSE, so existing Claude/`mcp-cli` clients are unaffected.

    - **Evaluation matrix (criteria from `prompt-stage5.md:433`):**

      | Revision | Transport | Version negotiation | Client compatibility | Audit surface | Supply chain | Migration cost |
      |----------|-----------|---------------------|----------------------|---------------|--------------|----------------|
      | 2024-11-05 (current pin) | stdio + HTTP+SSE; two endpoints | `initialize` only | Claude Code and `mcp-cli` work today | small, reviewed in AI-P07 | no new deps | zero (status quo) |
      | **2025-03-26 (target)** | streamable HTTP (single endpoint semantics: POST/GET/DELETE, `Accept: application/json, text/event-stream`) | `initialize` + `MCP-Protocol-Version` header | stdio unchanged; legacy endpoints unchanged; streamable clients opt in | new: session-id lifecycle, resumable SSE, origin/method discipline | no new deps (existing `axum =0.8.9`, Noise-XX) | opt-in flag + one new route; no wire change on existing paths |
      | 2025-06-18 (deferred) | streamable HTTP (HTTP+SSE removed) | `MCP-Protocol-Version` required | mandates OAuth 2.1 Resource Server + structured tool output — breaks our Noise-XX session model and typed error envelope | materially larger (OAuth token validation, structured output schema) | new auth deps | deferred: needs a separate auth ADR and client audit |

      The matrix rows describe the published revision summaries known at
      decision time; the authoritative spec texts were **not fetched** in the
      development environment (network access unavailable), so the exact
      revision wording must be re-checked against the spec at land. This is
      recorded explicitly as a non-locally-verifiable fact (FBP convention).

    - **Transport plan.** stdio is preserved unchanged (`--mcp-stdio`).
      `POST /mcp` and `GET /mcp/events` (legacy HTTP+SSE) remain byte-identical.
      A new `POST|GET|DELETE /mcp/stream` route implements streamable HTTP,
      gated by `[mcp] streamable_http = false` (default off). The same Noise-XX
      POST handshake authenticates it with `kind = "stream"`; `Mcp-Session-Id`
      aliases the existing session id; `MCP-Protocol-Version` is accepted on
      streamable requests. `initialize` negotiates `2024-11-05` (default when
      the client omits a version) and `2025-03-26`. Responses keep the Ed25519
      signed envelope (`signing.rs`) and `SessionAuthorizer` fail-closed writes
      (`-32002`) on every transport. No new crate dependency is introduced.

    - **Subscription extension (independent of the transport decision).**
      `subscribe_events` gains three event types: `FeeDelta` (parent→child
      `base_fee_per_gas` delta plus tip/active, emitted once per block),
      `UserOpLifecycle` (`submitted → pooled → bundled → included|rejected`,
      height-keyed, emitted from the real admission/bundle/receipt call sites),
      and `EscrowFeeContext` (fee context attached to the AI-P08 lifecycle
      projection, MCP-side only — `INDEXER_FORMAT_VERSION` and `LifecycleRecord`
      are unchanged). All reuse AI-P07's bounded ≤64-event frames, height-keyed
      history, `notifications/strangecoin/resubscribe` hint and pure filters.

    - **Future-upgrade criteria (fixing «when MCP spec stabilizes»).** Upgrade
      the default pin only when: (a) Claude Code and the reference `mcp-cli`
      round-trip are green on the target revision; (b) an ADR decides the
      OAuth 2.1 Resource Server question (2025-06-18+); (c) structured tool
      output is adopted by our clients; (d) the audit/supply-chain review of
      any new dependency is closed. Until then the opt-in route is the only
      streamable surface.

    - **FBP (explicit deviations).** (a) The endpoint is opt-in and separate
      (`/mcp/stream`) rather than the canonical single-endpoint streamable HTTP
      shape — chosen to guarantee non-breaking behaviour for existing clients.
      (b) OAuth 2.1 (2025-06-18) and structured tool output are not implemented.
      (c) `Last-Event-ID` replay is served from the existing height/seq-keyed
      bounded history (AI-P07), not a separate persistent event log.
      (d) `UserOpLifecycle` terminal states are receipt-derived and therefore
      tip-only (no receipts CF, pre-existing ADR-0024 limitation); this is
      surfaced honestly rather than fabricated for older blocks.

## Consequences

### Positive

- **LLM ecosystem interop without custom plugins.** One MCP server
  implementation serves Claude, GPT, Gemini, and any `mcp-cli`-compatible
  client.
- **Pure-core reuse preserves determinism.** MCP handler is a thin shell;
  all business logic lives in `strangecoin-core` (Stage 1 invariant).
- **Noise-XX reuse for HTTP+SSE auth.** No new crypto; the Stage 2 transport
  stack is reused.
- **Parallel facade to JSON-RPC.** MCP and `eth_*` JSON-RPC coexist — agents
  pick the surface that fits (MCP for LLM tool-calling, JSON-RPC for
  programmatic loops).

### Negative

- **stdio is local-only.** Remote agents must use HTTP+SSE, which requires
  running a server (ops burden) and managing Noise-XX auth.
- **MCP spec churn risk.** Spec version 2024-11-05 remains the default; the
  2025-03-26 streamable HTTP revision is available opt-in (amendment 16).
  Mitigation: the explicit future-upgrade criteria in amendment 16; later
  revisions (OAuth 2.1 / structured tool output) require a separate ADR.
- **Determinism testing overhead.** The `mcp_determinism` fuzz target requires
  N-node cross-check infrastructure (shared snapshot, parallel nodes). CI time
  cost: ~60s per run.
- **Response signing adds 88 bytes per response.** Ed25519 signature overhead.
  Negligible for tool calls; relevant for high-frequency `subscribe_events`
  streams (could batch-sign per SSE chunk).

### Neutral

- **MCP is not a replacement for JSON-RPC `eth_*`.** MCP serves LLM consumers;
  `eth_*` serves Ethereum tooling (MetaMask, WalletConnect). Both ship in
  Stage 4.

## Alternatives

### Alternative 1: stdio-only transport

- **Pros:** Simplest; no network; no auth needed (process isolation).
- **Cons:** Does not serve remote agents (cloud-hosted LLMs, multi-agent
  networks with separate hosts).
- **Why not chosen:** Remote agent use case is core to the AI-agent vision
  (ADR-0028). HTTP+SSE is required.

### Alternative 2: HTTP+SSE-only transport

- **Pros:** Universal; one transport to maintain.
- **Cons:** IDE plugin use case (local LLM, low-friction) requires stdio.
  Forcing HTTP+SSE for local use adds auth friction.
- **Why not chosen:** stdio is the MCP default for local IDE plugins; not
  shipping it breaks Claude Code / Cursor integration.

### Alternative 3: Custom JSON-RPC schema (non-MCP)

- **Pros:** No MCP spec dependency; can optimize for Strangecoin-specific
  needs.
- **Cons:** Loses LLM ecosystem interop; each LLM vendor needs a custom
  plugin; high maintenance burden.
- **Why not chosen:** Anti-goal (ARCHITECT.md §19.7 — no custom LLM-plugin
  protocol per vendor).

### Alternative 4: MCP-over-WebSocket

- **Pros:** Bidirectional; lower latency than HTTP+SSE for `subscribe_events`.
- **Cons:** Not in MCP spec 2024-11-05 (which fixes stdio + HTTP+SSE);
  implementing non-spec transport fragments the ecosystem.
- **Why not chosen:** Spec compliance is more valuable than the latency
  improvement for Stage 4.

## Related

- [ADR-0009](0009-events-bus.md) — NodeEvent bus (Stage 1; reused for `subscribe_events`)
- [ADR-0020](0020-noise-protocol-framework.md) — Noise transport (reused for HTTP+SSE auth)
- [ADR-0024](0024-storage-schema-and-engine.md) — Storage schema (Stage 3; provides `StorageEngine::get_tx` for resource lookups)
- [ADR-0028](0028-strangecoin-as-cryptocurrency-for-ai-agents.md) — AI agent vision (this ADR operationalizes it for MCP)
- [ADR-0030](0030-acp-agent-communication-protocol.md) — ACP (complementary agent-to-agent transport)
- [ADR-0031](0031-professional-ui-replacement.md) — Professional UI (Settings screen toggles MCP)
- [ARCHITECT.md §19.3](../../analytics/ARCHITECT.md) — MCP server subsystem
- [docs/spec/mcp_server.md](../spec/mcp_server.md) — MCP server spec (tool schemas, resource URIs, transport details, auth flow, determinism, response signing, lifecycle)
- [Model Context Protocol](https://modelcontextprotocol.io) — MCP standard
- [MCP spec 2024-11-05](https://spec.modelcontextprotocol.io/spec/2024-11-05/) — pinned spec version
- [mcp-cli](https://github.com/chrishayuk/mcp-cli) — reference client used
  for the round-trip test (PyPI `mcp-cli`, installed via `uvx`; the
  original `modelcontextprotocol/mcp-cli` link 404s)
