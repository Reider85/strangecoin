# Strangecoin Explorer REST API (`/api/v1/*`)

**Status:** Implemented (2026-12-02, `[S4-core-P05]` — deviations in §6)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P05
**Related specs:** [rpc_api.md](rpc_api.md) (same `ChainBackend` seam), [devnet.md](devnet.md) (local stand)
**Machine-readable contract:** [explorer_api.yaml](explorer_api.yaml) (OpenAPI 3.0.3; CI-synced with `explorer::ROUTES`)
**Spec version:** 1.0
**Invariants enforced:** #23 (deterministic tool/RPC outputs), #10 (chain id binding)
**Wire surface:** read-only HTTP/GET on `127.0.0.1:8547`, opt-in `[explorer]`

## 1. Architecture

```
SPA (S4-ui-P01)
  → GET /api/v1/{blocks,txs,addresses,contracts,events,search}
    → crates/strangecoin-api/src/explorer (feature `explorer`, axum)
      → ChainBackend (same seam as eth_*/sc_*)
        → BlockchainFacade → RocksDB O(1) indices (S3-P09) / EventBus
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
| `GET /api/v1/contracts/{address}` | code hash/size + storage root | account/code point-get | `abi=null`, `abi_available=false`, `source_verified=false` |
| `GET /api/v1/events?contract=&topic=&from_block=&to_block=&cursor=&limit=` | log viewer | `tip_receipts()` filtered | `historical_available=false` outside tip |
| `GET /api/v1/search?q=` | classify txid/hash/height/address | O(1) indices for tx/hash/height | address hit is a non-exhaustive candidate (`scan_truncated=true`) |
| `GET /health` | liveness | chain id + tip | no wall-clock field |

Pagination uses `cursor` (height for blocks, tx index for block txs, log index
for events) and `limit` (default 20, clamped to `[explorer] max_limit ≤ 100`).
`next_cursor=null` means the scan ended; `truncated=true` marks a configured
bound. All JSON structs have fixed field order, so repeated requests are
byte-identical (invariant #23).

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

1. **No S4-core-P07 indexer**: the prompt allows degradation to direct node
   queries. txid/block-hash/height search are O(1) via S3-P09; address search
   is a bounded `scan_blocks` height scan and is marked `scan_truncated=true`,
   `address_index_available=false` — never presented as a complete result.
2. **Tip-only events**: ADR-0024 has no receipts CF; a historical range
   returns an empty page with `historical_available=false` rather than a
   silently incomplete log list. Wiring an event index is S4-core-P07/Stage 5.
3. **ABI / source verification unavailable**: JSON ABI is tooling-side
   (Stage 1.5) and the SDK verifier result (S4-core-P03) is not persisted;
   contract views report `abi=null`, `abi_available=false`,
   `verification_available=false` instead of guessing.
4. **In-process listener, not a standalone tool crate**: the prompt allows
   `crates/strangecoin-api` feature `explorer`; reusing the pinned axum/tower
   stack and `ChainBackend` avoids a second RPC client and keeps the surface
   read-only by construction. `tools/explorer/backend/` therefore holds the
   runbook and curl examples, not Rust code.
5. **Opt-in root feature**: `explorer` is absent from `default`, mirroring
   `[rpc]`/`[mcp]` port discipline; the SPA dev flow must enable it explicitly.
6. **No new ADR**: transport choice is recorded here and in the commit, per
   the `rpc_api.md` / `sdk.md` precedent (Stage 4 core track).

## 7. Verification evidence

- `tests/explorer_rest.rs`: pagination determinism (byte-identical repeat),
  search golden vectors, O(1) lookup proof with a counting backend, deterministic
  rate limiting, 405 write refusal, honest-caveat fields.
- `tests/explorer_openapi_sync.rs`: code ↔ YAML route/parameter sync.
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
