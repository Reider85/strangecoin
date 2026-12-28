# Strangecoin Explorer REST API (`/api/v1/*`)

**Status:** Implemented (2026-12-02, `[S4-core-P05]`; BF-S4-P01 — eth_call proxy, events honesty and indexer wiring — deviations in §6)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P05
**Related specs:** [rpc_api.md](rpc_api.md) (same `ChainBackend` seam), [devnet.md](devnet.md) (local stand)
**Machine-readable contract:** [explorer_api.yaml](explorer_api.yaml) (OpenAPI 3.0.3; CI-synced with `explorer::ROUTES`)
**Spec version:** 1.0
**Invariants enforced:** #23 (deterministic tool/RPC outputs), #10 (chain id binding)
**Wire surface:** read-only HTTP/GET on `127.0.0.1:8547`, opt-in `[explorer]`

## 1. Architecture

```
SPA (S4-ui-P01)
  → GET /api/v1/{blocks,txs,addresses,contracts,events,fees,userops,paymaster,search,contracts/*/call}
    → crates/strangecoin-api/src/explorer (feature `explorer`, axum)
      → ChainBackend (same seam as eth_*/sc_*: read_only_call for `call`)
        → BlockchainFacade → RocksDB O(1) indices (S3-P09) / EventBus
          → ChainEvent::UserOpLifecycle (bounded height-keyed digest, S5-ui-P02)
      → EventLogIndex (injected; implemented by strangecoin-indexer)
        → indexer RocksDB (history below tip) | UnavailableEventIndex (tip-only)
```

The explorer is an **in-process listener over the node facade**, not a second
chain client. No write proxy exists: only GET routes are registered; POST to
any declared path is answered by axum with `405 Method Not Allowed`. The
listener is off unless `[explorer] enabled = true` **and** the root crate is
built with `--features explorer`.

## 2. Endpoints

| Path | Purpose | Source | Honest caveat |
|------|---------|--------|---------------|
| `GET /api/v1/blocks?cursor=&limit=` | desc height pages | Blocks CF point-get | cursor above tip → 400 |
| `GET /api/v1/blocks/{height_or_hash}/txs?cursor=&limit=` | block tx list | block payload, index order | 404 when absent |
| `GET /api/v1/txs/{txid}` | tx detail | txid→(height,index)+raw (S3-P09), then mempool | receipt is `null` unless tx is in tip (ADR-0024) |
| `GET /api/v1/addresses/{address}` | balance/nonce + tx list | state CF + bounded height scan | `scan.truncated`, `address_index_available=false` |
| `GET /api/v1/contracts/{address}` | code hash/size + storage root | account/code point-get | `abi=null`, `abi_available=false`, `verification="unavailable"` |
| `GET /api/v1/contracts/{address}/call?data=&gas=` | read-only eth_call proxy | shared `read_only_call` VM frame | GET only (POST → 405); calldata ≤ 2048 bytes; gas-bounded; timeout is a wrapper budget (sync wasm frame not preemptible) |
| `GET /api/v1/events?contract=&topic=&from_block=&to_block=&cursor=&limit=` | log viewer | live `EventLogIndex`, else `tip_receipts()` | `source` is `index`/`tip-only`; `truncated`/`available_from` mark coverage; tip-only never claims history |
| `GET /api/v1/fees` | EIP-1559 fee history, presets, burn total, reward split | `ChainBackend` + `core::economics::fee_market` | `active=false` and zeroed fees before SCIP-3; `source` is `receipts` (tip) or `reservations` (historical window, no receipts CF, ADR-0024 Am.F) |
| `GET /api/v1/userops?cursor=&limit=` | pooled UserOps + height-keyed lifecycle | `ChainBackend::user_op_pool_entries` + `ChainEvent::UserOpLifecycle` digest | `source` is `pool+lifecycle` or `pool-only`; `historical_available` is false without a lifecycle digest |
| `GET /api/v1/userops/{hash}` | one UserOp pool entry, lifecycle, tip receipt and sponsor | pool point lookup + digest + tip receipt | receipt is `null` unless in tip; `sponsor` from `paymaster_and_data` only |
| `GET /api/v1/paymaster/{address}?agent=` | deposit, quota and policy | on-chain slot `blake3(agent)` + node `[paymaster]` config | `policy_available`/`deposit_available`/`quota_available` distinguish chain state from node-local config |
| `GET /api/v1/search?q=` | classify txid/hash/height/address | O(1) account lookup + indices | address hit requires an existing account; history still bounded (`scan_truncated=true`); unknown → `hit=null` |
| `GET /health` | liveness | chain id + tip | no wall-clock field |

Pagination uses `cursor` (height for blocks, tx index for block txs, log index
for events) and `limit` (default 20, clamped to `[explorer] max_limit ≤ 100`).
`next_cursor=null` means the scan ended; `truncated=true` marks a configured
bound. All JSON structs have fixed field order, so repeated requests are
byte-identical (invariant #23).

Transaction `kind` is the public projection of the core transaction enum:
`transfer`, `create`, `call`, `sealed`, `reveal`, `validator_deposit`
(S5-core-P07). A validator deposit is gas-free and carries no calldata
(`input="0x"`, `gas_limit=0`); its `to` is the validator address.

## 3. Determinism and safety

- No `SystemTime::now()` / `Instant::now()` / RNG in any handler or response
  body. The production clock is read only once, at the rate-limit middleware
  edge; tests inject a fixed clock via `ExplorerState::with_clock`.
- Rate limit: the same pinned token bucket as S4-core-P01 (`try_consume_at`,
  fixed-point arithmetic, bounded keys), per client IP; poisoned lock = fail
  closed. CORS is an explicit origin allowlist (never `permissive()`).
- `Cache-Control: public, max-age=<config>` only for content-addressed
  (`/txs/*`, `/blocks/*/txs`) paths; `no-store` for tip-derived responses.
- Inputs fail closed: bad hex/cursor/query → typed 400 JSON, unknown address →
  404, unknown search query → `hit: null` (never a fabricated entity).

## 4. Configuration

```toml
[explorer]
enabled = false            # opt-in, loopback only
http_port = 8547           # must differ from rpc.http_port / rpc.ws_port
requests_per_minute = 600
max_limit = 20             # 1..=100
scan_blocks = 1000         # bounded address-scan window
allowed_origins = []       # explicit CORS allowlist; empty = no CORS headers
cache_max_age_secs = 3600
call_timeout_ms = 5000    # read-only call wrapper budget; 0 rejected
```

`Config::validate()` rejects port collisions, zero budgets and out-of-range
limits at load time. `tools/explorer/backend/` has the operator runbook.

## 5. OpenAPI sync check

`crates/strangecoin-api/tests/explorer_openapi_sync.rs` compares
`explorer::ROUTES` (code) with the path inventory of `explorer_api.yaml` and
checks that every query parameter name used by handlers is documented. CI runs
it with `cargo test -p strangecoin-api --features explorer --test explorer_openapi_sync`;
the CI job itself is not locally verifiable (no CI run from this host).

## 6. Fixed deviations (FBP)

1. **No address-history index**: txid/block-hash/height search are O(1) via
   S3-P09; address existence is confirmed by the O(1) account lookup, but its
   transaction history is still a bounded `scan_blocks` height scan marked
   `scan_truncated=true` / `address_index_available=false` — never presented
   as complete. A bech32 prefix alone no longer produces a `hit`.
2. **Events coverage is explicit**: ADR-0024 has no receipts CF, so the node's
   `tip_receipts()` covers only the current tip. With a live indexer
   (`source:"index"`, `EventLogIndex`) rows below tip are served when they were
   indexed while adopted; `bootstrap()` cannot backfill logs for blocks that
   predate indexing, so `available_from`/`truncated` report the real coverage.
   Without an indexer the response is `source:"tip-only"`,
   `historical_available=false` for every range, `available_from=tip`.
   `INDEXER_FORMAT_VERSION=3` makes older event rows fail closed (reindex).
3. **ABI / source verification unavailable**: JSON ABI is tooling-side
   (Stage 1.5) and the SDK verifier result (S4-core-P03) is not persisted;
   contract views report `abi=null`, `abi_available=false`,
   `verification_available=false` and the unified marker
   `verification="unavailable"` instead of guessing.
4. **In-process listener, not a standalone tool crate**: the prompt allows
   `crates/strangecoin-api` feature `explorer`; reusing the pinned axum/tower
   stack and `ChainBackend` avoids a second RPC client and keeps the surface
   read-only by construction. `tools/explorer/backend/` therefore holds the
   runbook and curl examples, not Rust code.
5. **Opt-in root feature**: `explorer` is absent from `default`, mirroring
   `[rpc]`/`[mcp]` port discipline; the SPA dev flow must enable it explicitly.
6. **No new ADR**: transport choice is recorded here and in the commit, per
   the `rpc_api.md` / `sdk.md` precedent (Stage 4 core track).
7. **Fee history source (S5-ui-P01 / ADR-0024 Amendment F)**: historical
   receipts are not persisted (ADR-0024), so `gas_used_ratio` and window
   `burn_total`/`reward_split` are reservation-derived
   (`sum(tx_gas_limit) / BLOCK_GAS_LIMIT`, matching `eth_feeHistory`), with
   `source: "reservations"`; the tip block uses real `tip_receipts()` and
   `decompose_fee` with `source: "receipts"`. Presets are deterministic
   p25/p50/p75 nearest-rank percentiles (ADR-0036 Amendment F), not predictions.
   The history window inherits `eth_feeHistory`'s one-row-per-height padding
   for absent heights (BF-S5-003).
8. **Read-only call timeout**: `call_timeout_ms` bounds the async wrapper only;
   a running synchronous wasm frame is not preemptible (same limitation as
   `eth_call`). Gas and the 2048-byte calldata cap bound the actual work.
9. **AA data sources (S5-ui-P02 / ADR-0024 Amendment G)**: UserOp lifecycle is
   a bounded in-memory height-keyed digest of `NodeEvent::UserOpLifecycle`,
   never a historical index; receipts remain tip-only. `TxDetail.sponsor` is
   derived from `core::aa::decode_bundle` + `paymaster_address` on EntryPoint
   `0x08` calls (`null` when unsponsored). Paymaster policy/quota is node-local
   `[paymaster]` config and is flagged `policy_available`/`quota_available`
   separately from the on-chain `agent_deposit`.

## 7. Verification evidence

- `tests/explorer_rest.rs`: pagination determinism (byte-identical repeat),
  search golden vectors, O(1) lookup proof with a counting backend, deterministic
  rate limiting, 405 write refusal, honest-caveat fields, plus BF-S4-P01:
  read-only call golden + oversized calldata + 405, indexed history below tip,
  tip-only truncation flags, unknown-bech32 address, `verification` marker,
  and `validator_deposit` detail/list projection.
- `tests/explorer_openapi_sync.rs`: code ↔ YAML route/parameter sync (incl.
  `data`/`input`/`gas`) and `TxSummary.kind` enum coverage.
- `tests/indexer.rs`: `EventLogIndex` coverage envelope over historical rows
  and fail-closed rejection of `INDEXER_FORMAT_VERSION=2`.
- `src/config.rs` unit tests: `[explorer]` parsing, defaults, invalid settings
  (`cargo test --features explorer --lib config::tests::explorer` — 2 green).
- Measured locally: `cargo test -p strangecoin-api --features explorer` — 83
  tests green; `cargo clippy -p strangecoin-api --lib --features explorer --
  -D warnings` — clean; `cargo fmt --all -- --check` — clean.
- **Not locally verified**: the full `cargo test --workspace` run was started
  but stopped during the second cold RocksDB C++ rebuild triggered by the
  mandatory disk-budget cleanup (37 GB free → pruning stale `target/debug/deps`
  artifacts). CI-only steps (the OpenAPI sync job) are also not verifiable
  from this host; the underlying test itself passes locally.
