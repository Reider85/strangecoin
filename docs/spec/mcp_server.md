# Strangecoin MCP (Model Context Protocol) Server Spec

**Status:** Implemented (2026-11-18 `[S4-AI-P02]`; hardened 2026-12-05 `[AI-P07]`;
typed SDK catalog codegen 2026-12-05 `[AI-P09]`; Stage 5 economy toolset
`[S5-mcp-P01]` (ADR-0029 amendment 15); spec-upgrade decision +
fee/UserOp subscriptions `[S5-mcp-P02]` (ADR-0029 amendment 16) —
implementation notes in §11)
**Implementation prompts:** `analytics/prompt-stage3.md` §9 `AI-P02`,
`analytics/prompt-stage4.md` §AI-P07, §AI-P09, `analytics/prompt-stage5.md` §S5-mcp-P01, §S5-mcp-P02
**Authoritative ADR:** [ADR-0029](../ADR/0029-mcp-server.md) (Accepted)
**Related specs:** [agent_integration.md](agent_integration.md), [acp_messages.md](acp_messages.md)
**Invariants enforced:** #23 (MCP tool output determinism — ARCHITECT §19.5 numbering)
**Threat vectors mitigated:** V-43 (MCP tool poisoning), V-44 (MCP rate
limit) — ARCHITECT §19.6 numbering; see the namespace note in §11 and
`THREAT_MODEL.md` rows `V-MCP-01/02`. V-46 (agent key theft via stdio pipe).
**MCP spec version:** 2024-11-05 (default, legacy transports); 2025-03-26
streamable HTTP available opt-in via `[mcp] streamable_http = true` (ADR-0029
amendment 16; upgrade requires ADR amendment)
**Spec version:** 1.4

---

## 1. Overview

Strangecoin exposes itself as an **MCP (Model Context Protocol) server** so
that any MCP-capable LLM (Claude, GPT, Gemini, open-weight via `mcp-cli`)
can read chain state and submit transactions without a custom plugin.

This spec defines:

- The **11 tools** (callable functions) the server exposes (7 baseline +
  4 economy tools from Stage 5; `estimate_fee` is extended with unit-price
  fields, ADR-0029 amendment 15).
- The **7 resources** (read-only URIs) the server exposes.
- The **2 transports** (stdio + HTTP+SSE) and their auth.
- The **output determinism** requirement (invariant #23).
- The **response signing** mechanism (V-43 mitigation).
- The **MCP lifecycle** the server implements.

MCP is a **parallel facade** to JSON-RPC `eth_*` — both ship in Stage 4.
MCP serves LLM tool-calling consumers; `eth_*` serves Ethereum tooling
(MetaMask, WalletConnect).

---

## 2. Tools (11)

Tools are callable functions exposed via `tools/list` and invoked via
`tools/call`. Each tool has a JSON schema (input + output).

### 2.1. `get_block`

```json
{
  "name": "get_block",
  "description": "Get a block by height or hash.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "height": {"type": "integer", "minimum": 0},
      "hash": {"type": "string", "pattern": "^[0-9a-f]{64}$"}
    },
    "oneOf": [{"required": ["height"]}, {"required": ["hash"]}]
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "height": {"type": "integer"},
      "hash": {"type": "string"},
      "prev_hash": {"type": "string"},
      "timestamp": {"type": "integer"},
      "tx_root": {"type": "string"},
      "state_root": {"type": "string"},
      "receipts_root": {"type": "string"},
      "txs": {"type": "array", "items": {"type": "object"}}
    }
  }
}
```

**Determinism (#23):** output is a pure function of chain state (blocks CF).
Same `height` → byte-identical JSON on every node at the same chain tip.

### 2.2. `get_balance`

```json
{
  "name": "get_balance",
  "description": "Get confirmed and pending balance for an address.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "address": {"type": "string", "pattern": "^rsc1[a-z0-9]{39}$"}
    },
    "required": ["address"]
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "confirmed": {"type": "string", "description": "atomic units, string to avoid precision loss"},
      "pending": {"type": "string"}
    }
  }
}
```

- `confirmed` — balance from `state` CF at current tip.
- `pending` — balance + pending mempool txs (incoming - outgoing).
- Address validation: bech32 with HRP `rsc1` (regtest), `tsc1` (testnet),
  `sc1` (mainnet).

### 2.3. `get_nonce`

```json
{
  "name": "get_nonce",
  "description": "Get the current nonce (tx count) for an address.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "address": {"type": "string", "pattern": "^rsc1[a-z0-9]{39}$"}
    },
    "required": ["address"]
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "nonce": {"type": "integer"}
    }
  }
}
```

### 2.4. `submit_tx`

```json
{
  "name": "submit_tx",
  "description": "Submit a signed transaction to the mempool.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "signed_tx_bytes": {"type": "string", "description": "hex-encoded canonical signed tx bytes"}
    },
    "required": ["signed_tx_bytes"]
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "txid": {"type": "string"},
      "status": {"type": "string", "enum": ["queued", "rejected"]},
      "reason": {"type": "string", "description": "present if status=rejected"}
    }
  }
}
```

- Server validates signature, checks mempool policy (RBF, double-spend, gas
  minimum), queues or rejects.
- `txid` is `blake3(canonical_signed_tx_bytes)` — deterministic from input.

### 2.5. `call_contract`

```json
{
  "name": "call_contract",
  "description": "Read-only contract call (eth_call equivalent). Does not modify state.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "address": {"type": "string", "pattern": "^rsc1[a-z0-9]{39}$"},
      "method": {"type": "string", "description": "4-byte blake3 method selector (hex) or ABI method name"},
      "args": {"type": "array"}
    },
    "required": ["address", "method", "args"]
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "result": {"type": "string", "description": "hex-encoded return bytes"},
      "gas_used": {"type": "integer"},
      "logs": {"type": "array", "items": {"type": "object"}}
    }
  }
}
```

- Executes via Stage 1.5 `wasmi` VM in read-only mode (`staticcall`).
- Does not consume on-chain nonce or gas.

### 2.6. `estimate_fee`

```json
{
  "name": "estimate_fee",
  "description": "Estimate gas and EIP-1559 fee (base fee + suggested tip) from the committed tip header.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "tx": {
        "type": "object",
        "properties": {
          "type": {"type": "string", "enum": ["transfer", "call", "create"]},
          "to": {"type": "string"},
          "amount": {"type": "string"},
          "method": {"type": "string"},
          "args": {"type": "array"},
          "calldata": {"type": "string"}
        },
        "required": ["type"]
      },
      "to": {"type": "string", "description": "flat form (S5-mcp-P01): destination of a call"},
      "data": {"type": "string", "description": "flat form: hex calldata"},
      "gas_limit": {"type": "integer", "description": "flat form: optional declared gas cap"}
    },
    "required": []
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "gas_units": {"type": "integer"},
      "fee_sc": {"type": "string"},
      "base_fee_per_gas": {"type": "integer"},
      "suggested_tip_per_gas": {"type": "integer"},
      "fee_market_active": {"type": "boolean"},
      "base_fee": {"type": "integer", "description": "alias of base_fee_per_gas (S5-mcp-P01)"},
      "suggested_tip": {"type": "integer", "description": "alias of suggested_tip_per_gas"},
      "max_fee": {"type": "integer", "description": "base fee + suggested tip (unit price)"}
    }
  }
}
```

Either the legacy `tx` form or the flat `{to, data, gas_limit}` form is
accepted. All fields are derived from the tip header and its transactions via
`core::economics::fee_market` pure functions — no fixed price constant and no
wall clock (S5-core-P03 closeout, ADR-0029 amendment 15). Parity: `max_fee`
equals `eth_gasPrice` and the `agent_estimateTaskCost` unit price.

### 2.7. `subscribe_events`

```json
{
  "name": "subscribe_events",
  "description": "Subscribe to chain events via SSE stream.",
  "inputSchema": {
    "type": "object",
    "properties": {
      "filter": {
        "type": "object",
        "properties": {
          "event_types": {"type": "array", "items": {"type": "string", "enum": ["BlockApplied", "TxConfirmed", "EventLog", "FeeDelta", "UserOpLifecycle", "EscrowFeeContext"]}},
          "addresses": {"type": "array", "items": {"type": "string"}},
          "event_sigs": {"type": "array", "items": {"type": "string"}}
        }
      },
      "from_height": {"type": "integer", "minimum": 0, "description": "replay history from this height (inclusive)"},
      "cursor": {"type": "integer", "minimum": 0, "description": "opaque continuation cursor (nextCursor)"},
      "limit": {"type": "integer", "minimum": 1, "description": "history page size, capped by [mcp] max_page"}
    }
  },
  "outputSchema": {
    "type": "object",
    "description": "SSE stream — each event is one JSON object",
    "properties": {
      "event_type": {"type": "string"},
      "data": {"type": "object"}
    }
  }
}
```

- Returns an SSE stream on both transports (stdio pushes signed notifications
  on stdout; HTTP uses a second session on `GET /mcp/events`).
- `from_height`/`cursor`/`limit` request a bounded height-keyed history page
  in the ack (`events` + optional `nextCursor`). The cursor is an opaque
  sequence token derived from event ordering; `from_height` is inclusive and
  deterministic (AI-P07).
- Event content per event is deterministic; timing is not (event-driven).
- Frames carry at most 64 events (`params.events`); `params.event` +
  `params.signature` keep the single-event shape for existing clients, and
  `params.frameSignature` covers the whole batched frame. A slow consumer gets
  a signed `notifications/strangecoin/resubscribe` with `fromHeight`.
- `BlockApplied` — fires on every new block applied to chain.
- `TxConfirmed` — fires when a tx is included in a block.
- `EventLog` — fires on contract event logs (filtered by `event_sigs` and
  `addresses`).
- `FeeDelta` (S5-mcp-P02) — fires once per applied block after `BlockApplied`:
  `{height, base_fee_before, base_fee_after, suggested_tip, fee_market_active}`.
  Both bases come from the parent/child headers; the tip is the pure
  `fee_quote` median. No clock, no RNG.
- `UserOpLifecycle` (S5-mcp-P02) — `{height, hash, state, sender?, nonce?,
  reason?}` with states `submitted → pooled → bundled → included|rejected`.
  `submitted`/`pooled` come from the real admission seam, `bundled` from the
  committed EntryPoint bundle, terminal states from the receipt (tip-only —
  no receipts CF, documented FBP). Emission order is fixed and height-keyed.
- `EscrowFeeContext` (S5-mcp-P02) — `{height, task_hash, state, base_fee,
  suggested_tip, fee_market_active}` emitted alongside the AI-P08 escrow
  lifecycle projection. Fee context is MCP-side only: the indexer schema
  (`INDEXER_FORMAT_VERSION = 4`) is unchanged.

### 2.8. `fee_history` (S5-mcp-P01)

```json
{
  "name": "fee_history",
  "inputSchema": {
    "type": "object",
    "properties": {
      "blocks": {"type": "integer", "description": "requested span, capped at 16"},
      "cursor": {"type": "string", "description": "decimal height of the newest block in this page (defaults to tip)"},
      "limit": {"type": "integer", "description": "page size (<= blocks)"},
      "percentiles": {"type": "array", "items": {"type": "integer"}, "description": "tip percentiles, default [50]"}
    },
    "required": []
  },
  "outputSchema": {
    "type": "object",
    "properties": {
      "oldestBlock": {"type": "integer"},
      "baseFeePerGas": {"type": "array", "items": {"type": "integer"}},
      "gasUsedRatio": {"type": "array", "items": {"type": "string"}},
      "reward": {"type": "array"},
      "nextCursor": {"type": ["string", "null"]}
    }
  }
}
```

Mirrors `eth_feeHistory` exactly (same nearest-rank percentiles and gas
reservation-derived `gasUsedRatio`; historical receipts are not persisted —
FBP in ADR-0039). `gasUsedRatio` strings are integer-formatted with four
decimal digits: `"0.0000".."0.9999"` below the gas limit and exactly
`"1.0000"` on a full block (BF-S5-002). `baseFeePerGas`, `gasUsedRatio` and
`reward` always hold exactly one row per height in `[oldestBlock..=newest]`;
an absent height is zero-padded (`0`, `"0.0000"`, zero rewards) so positional
indexing cannot shift (BF-S5-003; same padding in `eth_feeHistory`).
Pagination is deterministic; no clock or RNG.

### 2.9. `get_userop_status` (S5-mcp-P01)

Input `{hash}` (32-byte hex), output
`{hash, status: pooled|included|rejected|not_found, height, sender, nonce}`.
Status is derived from the isolated UserOp pool and the honest tip-only
EntryPoint receipt lookup; unknown hashes return typed `-32001`. There is no
core `UserOpStatus` enum yet and `bundled` is not distinguishable in P01
(FBP in ADR-0029 amendment 15; lifecycle subscriptions arrive in P02).

### 2.10. `paymaster_quote` (S5-mcp-P01)

Input `{agent, op}` where `op` is a hex-encoded canonical UserOperation;
output `{contract, agent, deposit, floor, quota_used, quota_limit, window,
max_gas_per_op, verdict}` with verdict one of `ok`, `insufficient_deposit`,
`quota_exhausted`, `policy_denied`, `unavailable`. This tool is **read-only**:
the quota is read via `PaymasterQuota::used`; real consumption stays inside
`agent_sponsorTx`. An unconfigured paymaster returns `unavailable` (honesty).

### 2.11. `submit_userop` (S5-mcp-P01, write)

Input `{user_op, session_token}`; output
`{user_op_hash, status: pooled|rejected, reason?}`. Session authorization
reuses the AI-P07 `SessionAuthorizer` seam with
`SessionPermission::SubmitTransaction`; missing/invalid token yields signed
`-32002` on **every** transport (stdio included). Admission to the isolated
pool is performed by the node facade; rejections are honest `rejected`
results, never fabricated success.

---

## 3. Resources (7)

Resources are read-only URIs exposed via `resources/list` and read via
`resources/read`. URI scheme: `chain://`.

### 3.1. `chain://tip`

Returns the latest block header (same as `get_block` output but header
only — no txs).

### 3.2. `chain://block/{height_or_hash}`

Returns a full block (header + txs). `{height_or_hash}` is either an
integer height or a 64-char hex hash.

`resources/read` accepts optional `cursor` (tx index, default 0) and `limit`
(default/capped by `[mcp] max_page`, 64). The returned `txs` array is the
requested page; `totalItems` reports the full count and a `nextCursor` is
included at the top level while more transactions remain. Other resources do
not accept `cursor`/`limit` → `-32602`. Oversized pages → typed `-32030`.

### 3.3. `chain://tx/{txid}`

Returns a transaction + its receipt (status, gas used, logs).

### 3.4. `chain://contract/{address}`

Returns contract info: code (WASM bytes, base64), storage root, ABI (JSON).

### 3.5. `chain://fees` (S5-mcp-P01)

Current fee-market snapshot `{base_fee_per_gas, suggested_tip_per_gas,
max_fee_per_gas, fee_market_active}` — the same pure derivation as
`estimate_fee`.

### 3.6. `chain://userop/{hash}` (S5-mcp-P01)

UserOp status view (`status`, `height`, `sender`, `nonce`), derived exactly as
`get_userop_status`.

### 3.7. `chain://paymaster/{address}` (S5-mcp-P01)

Read-only operator policy for the configured paymaster contract
(`deposit_floor`, `quota_window_blocks`, `per_agent_quota`, `max_gas_per_op`,
`whitelist`, `allowed_methods`, `rate_limit_per_minute`, `enabled`). A
non-configured address returns typed `-32001`; no values are fabricated.

---

## 4. Transports

### 4.1. stdio (default, local-only, no auth)

The MCP server reads JSON-RPC 2.0 requests from stdin (newline-delimited)
and writes responses to stdout. Suitable for IDE plugins (Claude Code,
Cursor) that spawn the Strangecoin node as a child process.

```
Client (IDE plugin)
    │
    │ spawn: strangecoin --mcp-stdio
    │
    ▼
Strangecoin node (child process)
    │
    │ stdin  → JSON-RPC requests (newline-delimited)
    │ stdout → JSON-RPC responses + SSE stream for subscribe_events
    │
    ▼
Chain state (RocksDB)
```

**Security:** relies on process isolation. The IDE plugin spawns the node
with restricted capabilities (no network access needed if using local
regtest chain). No auth required — the parent process is trusted.

### 4.2. HTTP+SSE (remote-capable, requires auth)

The MCP server runs as an HTTP endpoint:

- `POST /mcp` — JSON-RPC 2.0 request/response (for tools/call,
  tools/list, resources/read, etc.)
- `GET /mcp/events` — SSE stream (for `subscribe_events`)

**Auth:** Noise-XX handshake (ADR-0020) reuse from `strangecoin-net::noise`.

```
Client (remote agent runtime)
    │
    │ 1. Noise-XX handshake (agent presents node_id or ephemeral key
    │    derived from agent keypair per ADR-0028)
    │
    ▼
Strangecoin node (HTTP+SSE server)
    │
    │ 2. ChaCha20-Poly1305 encrypted transport
    │
    │ POST /mcp  → JSON-RPC requests
    │ GET  /mcp/events → SSE stream
    │
    ▼
Chain state
```

**Config:**

```toml
[mcp]
enabled = true
transport = "both"  # "stdio" | "http-sse" | "both"
http_listen = "127.0.0.1:9001"  # bind addr for HTTP+SSE
streamable_http = false  # S5-mcp-P02: opt-in 2025-03-26 route
```

### 4.3. Streamable HTTP (opt-in, 2025-03-26)

S5-mcp-P02 / ADR-0029 amendment 16 adds the 2025-03-26 streamable HTTP
revision **alongside** the unchanged legacy endpoints. It is enabled only by
`[mcp] streamable_http = true`; with the default `false` the route table is
byte-identical to 4.1/4.2. stdio remains the interop transport for Claude Code
and `mcp-cli` clients pinned to 2024-11-05.

- `POST /mcp/stream` — one JSON-RPC message; `Mcp-Session-Id` (legacy alias
  `X-Mcp-Session`) carries the Noise-XX session id, `MCP-Protocol-Version`
  (when present) must be `2024-11-05` or `2025-03-26` (else HTTP 400).
  `initialize` negotiates the version; a `subscribe_events` call upgrades the
  POST answer to an SSE stream when `Accept` includes `text/event-stream`.
- `GET /mcp/stream` — server-initiated SSE, resumable through `id:` +
  `Last-Event-ID` (or `?last_event_id=`) served from the bounded AI-P07 history.
- `DELETE /mcp/stream` — terminates the session (204).
- **Auth/integrity:** the same Noise-XX handshake with `kind = "stream"`,
  the same `SessionAuthorizer` fail-closed write gate (`-32002`) and the same
  Ed25519 signed envelope (V-43/V-46). Bodies remain Noise-framed base64
  (FBP: not plain `application/json`) to preserve the existing transport
  guarantees; every SSE event carries both per-event and frame signatures.

**FBP:** the endpoint is opt-in and separate rather than the canonical
single-endpoint streamable HTTP shape; OAuth 2.1 and structured tool output
(2025-06-18+) are out of scope and recorded as future-upgrade criteria in
ADR-0029 amendment 16.

---

## 5. Output determinism (invariant #23)

Every tool output (except `subscribe_events` stream content, which is
event-driven) is a pure function of chain state:

- **No `SystemTime::now()` calls** in tool handlers.
- **No random values.**
- **No peer state** (peer list, sync status — these are operator-only,
  exposed in UI dashboard UI-P04, not in MCP).
- **Canonical serialization:** sorted JSON keys, deterministic byte order
  for binary fields (hex-encoded).
- **Same `get_block(h)` returns byte-identical JSON on every node** at the
  same chain height.

### 5.1. Enforcement

- **Pure-core reuse:** MCP handler is a thin shell over `strangecoin-core`
  types (`Block`, `AccountState`, `Transaction`, `Receipt`). All business
  logic stays in pure-core.
- **CI fuzz target `mcp_determinism`:** N=3 nodes started from the same
  snapshot, `get_block(h)` called on each, responses byte-compared.
  `cargo +nightly fuzz run mcp_determinism -- -max_total_time=600`.
- **CI gate:** `cargo test -p strangecoin-mcp --features determinism-fuzz`
  must pass on every PR.

### 5.2. Non-deterministic fields (excluded from tools)

These are operator-only, surfaced via UI dashboard (UI-P04), not via MCP:

- Peer list (peer_id, addr, latency, score).
- Sync status (current height, tip height, queue depth).
- Mempool contents (top-N by fee).
- Node config (active features, enabled transports).

---

## 6. Response signing (V-43 mitigation)

Every MCP response carries a `signature` field:

```json
{
  "result": { ... tool output ... },
  "signature": "0x...128_hex_chars_Ed25519_over_canonical_json(result)...",
  "signer": "0x...64_hex_chars_node_id_Ed25519_pubkey..."
}
```

- `signature` = `Ed25519(node_id_privkey, canonical_json(result))`.
- `signer` = node's `node_id` Ed25519 pubkey (advertised in Stage 2 `HELLO`
  message).
- Client verifies signature against `signer` before trusting the result.
- Unsigned responses are rejected by spec-compliant clients.

This mitigates V-43 (MCP tool poisoning) — a MitM cannot forge responses
without the node's Ed25519 key, even if it controls the transport.

---

## 7. MCP lifecycle

The server implements the standard MCP lifecycle (spec 2024-11-05):

1. **`initialize`** — client sends capabilities; server responds with its
   capabilities (tools, resources, prompts-disabled, version).
2. **`initialized`** — client confirms initialization complete.
3. **`tools/list`** — client requests tool list; server returns 11 tool
   schemas.
4. **`tools/call`** — client invokes a tool with args; server returns
   result (signed).
5. **`resources/list`** — client requests resource URIs; server returns 7
   resource URI templates.
6. **`resources/read`** — client reads a resource by URI; server returns
   content (signed).
7. **`notifications/subscribe`** (for `subscribe_events`) — client
   subscribes to event stream; server sends SSE events (per-event signed).
8. **`shutdown`** — client requests server shutdown; server cleans up.

---

## 8. Crate structure

```
crates/strangecoin-mcp/
├── Cargo.toml
├── src/
│   ├── lib.rs           # McpBackend trait, McpServer (JSON-RPC 2.0 handler)
│   ├── stdio.rs         # stdio transport
│   ├── http_sse.rs      # HTTP+SSE transport (axum or hyper)
│   ├── auth.rs          # Noise-XX reuse for HTTP+SSE
│   ├── signing.rs       # Ed25519 response signing + verification helpers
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

**Dependencies:**

- `strangecoin-core = { path = "../strangecoin-core" }` (pure types)
- `strangecoin-storage = { path = "../strangecoin-storage" }` (StorageEngine for lookups)
- `serde_json = "=x.y.z"` (canonical serialization; pinned per Stage 3 precedent)
- `tokio` (async runtime for SSE)
- `snow = "=x.y.z"` (Noise-XX reuse from Stage 2)
- `axum` or `hyper` (HTTP+SSE server)
- `ed25519-dalek` (response signing; same crate as Stage 2 node_id)

---

## 9. Test plan

`tests/mcp_server.rs` (root crate — facade-based tests cannot live in the
mcp crate, ADR-0029 amendment 3):

| Test | What it verifies | Status (AI-P02 + AI-P07) |
|------|------------------|-----------------|
| `mcp_stdio_get_block_round_trip` | stdio transport, `tools/call get_block(1)` → JSON response, byte-identical across N=3 nodes (#23) | ✅ green (adopt-pattern chain, shared signing seed → whole envelope byte-identical) |
| `mcp_http_sse_auth` | HTTP+SSE requires Noise-XX; reject unauthenticated | ✅ green (401 no/unknown session, 400 kind-mismatch, encrypted+signed round-trip after handshake) |
| `mcp_response_signature` | Every response carries Ed25519 signature; client verifies | ✅ green (tamper/unsigned/wrong-key all rejected) |
| `mcp_cli_reference_compat` | Round-trip with reference `mcp-cli` client | ✅ env-gated — setup below |
| `mcp_lifecycle_mcp_cli_sequence` | Always-on scripted version of the same wire sequence (initialize → initialized → tools/list → tools/call → resources/* → shutdown) | ✅ green |
| `mcp_determinism_3_nodes` | N=3 nodes from the same snapshot; `get_block`/`get_balance`/`estimate_fee`/`chain://tip` byte-identical | ✅ green |
| `mcp_subscribe_events_sse` | `GET /mcp/events` delivers encrypted, signed `BlockApplied` notifications | ✅ green |
| `mcp_resource_chain_tip` | `resources/read chain://tip` returns the latest block header | ✅ green |
| `mcp_pagination_determinism` | cursor pages of `chain://block/{h}` byte-identical across N=3 | ✅ green (AI-P07) |
| `mcp_write_tool_auth_fail_closed` | `submit_tx` without a valid session → signed `-32002` on stdio **and** HTTP+SSE | ✅ green (AI-P07) |
| `mcp_write_tool_real_session_authorization` | real AI-P06 height-based session passes the authorizer (gated by `rpc`) | ✅ green (AI-P07 extra) |
| `mcp_resource_size_caps` | `limit > max_page` and oversized resource body → signed `-32030` | ✅ green (AI-P07) |
| `mcp_large_block_page_is_bounded` | 200-tx block: one page ≪ whole resource, `totalItems`/`nextCursor` | ✅ green (AI-P07 extra) |
| `mcp_eventsubscription_frame_bounded` | SSE frame ≤64 events, frame/compat signatures, height-keyed history page | ✅ green (AI-P07) |
| `mcp_applied_block_notification_is_one_bounded_frame` | real committed block → one signed event frame (height/hash from the applied block) | ✅ green (AI-P07 extra) |
| `mcp_economy_tools_round_trip` | flat `estimate_fee`, paginated `fee_history`, `chain://fees`, typed unknown UserOp | ✅ green (S5-mcp-P01) |
| `mcp_submit_userop_auth_fail_closed` | `submit_userop` without/invalid session → signed `-32002` on stdio | ✅ green (S5-mcp-P01) |
| `mcp_paymaster_quote_is_read_only_and_honest` | quote is read-only, unconfigured paymaster honest, policy resource | ✅ green (S5-mcp-P01) |
| `mcp_economy_parity_with_eth_and_agent_fee_quote` | `estimate_fee.max_fee` == `eth_gasPrice` == agent unit price; fee history base fees byte-equal | ✅ green (S5-mcp-P01) |
| `mcp_streamable_http_round_trip_and_negotiation` | opt-in `/mcp/stream`: 401 without session, 2025-03-26 negotiation, signed envelope, `-32002` write gate, DELETE 204, legacy route unchanged | ✅ green (S5-mcp-P02) |
| `mcp_streamable_subscription_is_resumable_and_bounded` | POST→SSE ack, signed bounded frame, `id:` + `Last-Event-ID` replay | ✅ green (S5-mcp-P02) |
| `mcp_streamable_backpressure_sends_resub_hint` | slow consumer → signed resubscribe hint, no blocking | ✅ green (S5-mcp-P02) |
| `mcp_fee_delta_and_userop_subscription_events_are_height_ordered` | one bounded frame per block with FeeDelta; `submitted→pooled` from the real admission seam | ✅ green (S5-mcp-P02) |
| `mcp_userop_bundled_and_terminal_events_follow_the_committed_bundle` | committed EntryPoint bundle → `bundled` then receipt-derived terminal state | ✅ green (S5-mcp-P02) |

Crate-level (`crates/strangecoin-mcp/`):

- `cargo test -p strangecoin-mcp` — unit suite (signing, filters, canonical
  JSON, resource routing).
- `cargo test -p strangecoin-mcp --features determinism-fuzz` — mock-backend
  N=3 cross-check over every dispatch arm (`tests/determinism.rs`).

CI gates:

- `cargo test -p strangecoin-mcp` (all tests green)
- `cargo clippy -p strangecoin-mcp -- -D warnings` (green)
- `cargo +nightly fuzz run mcp_determinism -- -max_total_time=600` (no panic)
  — coverage-guided runs live in `.github/workflows/nightly.yml` (matrix
  entry `mcp_determinism`, uniform 1800 s per target); not runnable on the
  Windows dev host (cargo-fuzz gotcha, `fuzz/README.md`), verified locally
  via the stub-harness fallback (S2-P21 precedent).

### 9.1. `mcp-cli` reference-client setup (documented)

```text
# prerequisites: `uvx` on PATH (Python 3.11+), network for the first download
set STRANGECOIN_MCP_CLI_TEST=1
cargo test --test mcp_server mcp_cli_reference_compat -- --nocapture
```

The test seeds a temp regtest chain, writes `server_config.json` pointing
`command` at the built `strangecoin.exe` with
`["--mcp-stdio", "--mcp-data-dir", <temp>]`, then runs
`uvx mcp-cli tools --server strangecoin` with the temp directory as the
client's CWD (mcp-cli discovers `server_config.json` there — the published
releases ignore a pre-subcommand `--config-file`) and asserts all catalogued
tool names (11 at v5.0, read from `sdk/catalog/catalog.json`, BF-S5-009) come
back. Without the env var the test skips (CI stays offline);
everything it exercises is covered by
`mcp_lifecycle_mcp_cli_sequence`.

**AI-P07 FBP:** the reference round-trip remains env-gated. `ci.yml` has no
`uv`/`uvx` setup step and the first `uvx mcp-cli` run needs PyPI network
access; adding that to the hard-gate matrix would make local/CI runs
network-dependent. The prompt explicitly allows documenting the reason here
instead (КГ #5). Always-on scripted lifecycle coverage is the substitute.

---

## 10. Anti-goals

- **MCP server does not replace JSON-RPC `eth_*`.** Both ship in Stage 4;
  MCP for LLM consumers, `eth_*` for Ethereum tooling.
- **MCP server does not expose operator-only data.** Peer list, sync
  status, mempool contents, node config — these are surfaced in UI dashboard
  (UI-P04), not via MCP.
- **MCP server does not implement `prompts/*` MCP primitive.** Stage 4
  ships tools + resources only; prompts are optional in MCP and deferred
  to Stage 5+ if needed.
- **MCP server does not implement WebSocket transport.** Spec 2024-11-05
  fixes stdio + HTTP+SSE; WebSocket is non-spec.

---

## 11. Implementation notes (AI-P02 land)

Wire-level decisions taken while landing the scaffold (full deviation list:
ADR-0029 «Implementation amendments»):

- **Response envelope.** Every JSON-RPC response object carries `signature`
  + `signer` as top-level members next to `result`/`error` (JSON-RPC allows
  extra members): `signature = Ed25519(node_key, canonical_json(result))`,
  `signer = hex(node Ed25519 pubkey)`, `node_id = blake3(signer)` (Stage 2
  binding). Canonical JSON = `serde_json::Value` serialization (BTreeMap ⇒
  sorted keys); Ed25519 signatures are RFC 8032 deterministic, so identical
  payloads on identical keys are byte-identical.
- **`tools/call` result shape.** MCP 2024-11-05 `CallToolResult`:
  `{"content":[{"type":"text","text":"<canonical JSON of the tool output>"}],
  "isError":false}` — the §2 `outputSchema`s describe the JSON *inside*
  `text`. Backend failures (revert, missing account, unknown txid) are
  results with `isError:true`; argument-shape failures are JSON-RPC
  `-32602`.
- **HTTP handshake flow.** `POST /mcp/handshake` with
  `{"round":1,"kind":"rpc"|"sse","message":<b64 msg1>}` →
  `{"handshake_id","message":<b64 msg2>}`; then
  `{"round":3,"handshake_id","message":<b64 msg3>}` →
  `{"session","kind","node_id","signer"}`. Session ids are
  `blake3(handshake_hash ‖ counter)` — derived from the transcript, no RNG.
- **Session discipline.** One in-flight request per session (strict Noise
  nonce ordering); use a second `kind=sse` session for
  `GET /mcp/events?session=…` so POST responses and SSE events never
  interleave on one send-nonce sequence. Unauthenticated/unknown/wrong-kind
  sessions → 401/400 before any chain state is read.
- **`call_contract` payload rule.** `calldata` (hex) overrides;
  otherwise `method` must be an 8-hex-char selector and each `args` entry
  encodes as: `0x`-prefixed string → hex bytes, other string → UTF-8,
  integer → 8-byte LE, bool → one byte, array → flattened, object →
  `-32602` (no ABI on the node to type it).
- **stdio line cap** 4 MiB (`MAX_MESSAGE_BYTES`); over-limit → signed
  `-32600`. Tracing goes to **stderr** whenever `--mcp-stdio` is active.
- **CLI/config.** `strangecoin --mcp-stdio [--mcp-data-dir <path>]` runs
  the MCP-only child process (spec §4.1; requires the node *not* to hold
  the same RocksDB directory — exclusive process lock). The running node
  spawns the HTTP listener from `[mcp] enabled/transport/http_listen`
  (`enabled = false` by default — opt-in port). `transport = "stdio"` in
  config.toml only documents intent; stdio is flag-driven.

### AI-P07 hardening notes (ADR-0029 amendment 13)

- **Determinism audit (КГ #1).** No `SystemTime::now()`/RNG in chain-derived
  tool or resource output; `BlockHeader.timestamp` is consensus state. A clock
  enters only at the rate-limit edge (`try_consume_at`; exhaustion yields a
  typed `-32029` envelope by design); the only `Instant::now()` is the metrics
  timing edge. `tests/determinism.rs` and
  `fuzz/fuzz_targets/mcp_determinism.rs` cover paginated reads and history
  arms with N=3 byte-equality + `verify_envelope`.
- **Cursor semantics (FBP).** The prompt's literal "height cursor" is split:
  `chain://block/{h}` pages transactions by tx index (`cursor` = next tx
  index), while history paging uses an opaque sequence token with
  `from_height` as the inclusive height anchor. One height cannot index both
  a block's tx list and a derived-event stream; `totalItems`/`nextCursor`
  keep both deterministic.
- **Limits.** `[mcp] max_page` (default 64, load-validated 1..=4096) caps
  pages; `max_resource_bytes` (1 MiB) caps canonical JSON bodies. New signed
  codes: `-32029` `RateLimited`, `-32030` `TooLarge` (auth rejection reuses
  `-32002` `Rejected`).
- **V-44 token bucket.** `crates/strangecoin-mcp/src/limits.rs` holds a pure
  `try_consume_at(key, now_ms)` (fixed-point, clock injected at the edge,
  fail-closed when `max_keys` is exhausted). It mirrors
  `strangecoin-api/src/rate_limit.rs` because `strangecoin-api` already
  depends on this crate (cycle) and its peer-keyed net limiter does not fit
  MCP session IDs. Read tools and `resources/read` consume one token.
- **Write auth (КГ #3).** `submit_tx` needs `session_token`; the neutral
  `SessionAuthorizer` seam is implemented in the root crate by
  `src/mcp_authorizer.rs` over AI-P06's height-based `AgentSessionManager` +
  `MetaSessionStore`. Missing authorizer/token/permission → signed `Rejected`.
  `call_contract` is read-only (`read_only: true`) and stays anonymous; a
  future state-changing mode must use the same seam.
- **Subscriptions (КГ #2).** Both transports drain the live EventBus path in
  frames of ≤64 events, push to a bounded height-keyed history ring buffer,
  and use `try_send`/`try_lock` so a slow consumer cannot block consensus;
  a dropped frame is followed by a signed resubscribe hint. SSE capacity is
  bounded to 16 frames; the RPC session is separate from the SSE session
  (Noise nonce discipline).
- **Threat namespace.** This spec/ADR use ARCHITECT §19.6 V-43/V-44;
  `THREAT_MODEL.md` v3.4 records the same MCP vectors as `V-MCP-01/02` to
  avoid colliding with Stage 3 snapshot V-43/V-44.
- **AI-P09 typed catalog (spec v1.3).** The authoritative registry is
  `crates/strangecoin-mcp/src/tools/mod.rs::{names,schemas}` and
  `resources/mod.rs::{list,templates}` — not this prose (which has known
  historical schema drift). `cargo run -p strangecoin-sdk --example
  mcp_catalog_codegen --features codegen` writes Rust/TS/Python catalogs plus
  `sdk/catalog/catalog.json`; `crates/strangecoin-sdk/tests/mcp_catalog_sync.rs`
  proves exact name/URI/required-field parity, and CI verifies regeneration
  produces no diff. SDK typed helpers consume those constants; manual
   duplicate name literals in `mcp_client.rs`/`mcp.ts`/`mcp.py` were removed.

### S5-mcp-P01 notes (ADR-0029 amendment 15)

- At P01 land the wire protocol stayed pinned at 2024-11-05 and this document
  stayed at v1.3; the upgrade decision and the v1.4 bump landed with
  S5-mcp-P02 / amendment 16 (see the notes below).
- New tools/resources read exclusively via `McpBackend` neutral methods
  implemented on `BlockchainFacade` (`user_op_status`, `paymaster_info`,
  `paymaster_quote`, `submit_user_op`). The paymaster policy snapshot is
  injected only when `[paymaster] enabled`; otherwise the tools report
  `unavailable` instead of fabricating values.
- Determinism: fee values are fixed-point pure functions of the parent
  header; `paymaster_quote` never consumes quota; all new dispatch arms are
  covered by N=3 byte-identity tests and the extended `mcp_determinism` fuzz
  corpus (17 arms).
- Honesty/parity FBPs: compare unit prices rather than total `fee_sc` (MCP
  transfer gas 21 000 vs agent 0); UserOp `bundled` state was deferred to P02
  and is now available as a subscription event.

### S5-mcp-P02 notes (ADR-0029 amendment 16)

- Decision: upgrade to the 2025-03-26 revision as an **opt-in** `/mcp/stream`
  route; stdio and legacy HTTP+SSE remain byte-identical. Negotiation accepts
  `2024-11-05` (default) and `2025-03-26`; OAuth 2.1 / structured tool output
  (2025-06-18+) are explicit non-goals with recorded future-upgrade criteria.
- Bodies stay Noise-framed base64 and SSE events stay encrypted + signed
  (V-43/V-46 preserved). `SessionAuthorizer` gates write tools on the new
  transport too (`-32002` on a missing token).
- Subscriptions are pure and height-keyed: `FeeDelta` is derived from the
  parent/child headers, `UserOpLifecycle` from the real admission/bundle/
  receipt seams, `EscrowFeeContext` from the indexer lifecycle projection
  without changing `INDEXER_FORMAT_VERSION`. Fixed emission order per block,
  ≤64 events per frame, resub-hint on slow consumers, no clock/RNG.
- FBP: the endpoint is separate rather than canonical single-endpoint
  streamable HTTP; `Last-Event-ID` replay uses the bounded AI-P07 history,
  not a persistent event log; terminal UserOp states remain tip-only (no
  receipts CF).

## 12. References

- [ADR-0029](../ADR/0029-mcp-server.md)
- [MCP](https://modelcontextprotocol.io)
- [MCP spec 2024-11-05](https://spec.modelcontextprotocol.io/spec/2024-11-05/)
- [MCP spec 2025-03-26](https://spec.modelcontextprotocol.io/spec/2025-03-26/) — opt-in streamable HTTP target (text not fetched locally; see ADR-0029 am.16 FBP)
- [mcp-cli](https://github.com/modelcontextprotocol/mcp-cli) — reference client
- [ADR-0020](../ADR/0020-noise-protocol-framework.md) — Noise-XX (reused for HTTP+SSE auth)
- [agent_integration.md](agent_integration.md) — agent identity (V-46 mitigation context)
- [ARCHITECT.md §19.3/§19.5/§19.6](../../analytics/ARCHITECT.md)
- [prompt-stage3.md §9 AI-P02](../../analytics/prompt-stage3.md)
