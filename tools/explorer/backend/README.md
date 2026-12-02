# Explorer backend runbook (S4-core-P05)

Read-only REST backend for the Strangecoin web explorer. The Rust code lives
in `crates/strangecoin-api/src/explorer/` (feature `explorer`) and is served by
the node process — this directory holds the operator runbook and examples.
The machine-readable contract is `docs/spec/explorer_api.yaml`; the honest
limitation list is `docs/spec/explorer_api.md` §6.

## Build (Windows host preamble applies — see AGENTS.md)

```powershell
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"; $env:CARGO_HOME = "C:\rt\cargo_home"
cargo build --features explorer
```

The root feature is **opt-in** (not in `default`). It enables the pinned
`strangecoin-api` explorer module and reuses the node's `ChainBackend` seam.

## Enable

`config.toml` (listener binds loopback only; put a reverse proxy in front for
TLS/public access):

```toml
[rpc]
enabled = true
http_port = 8545
ws_port = 8546

[explorer]
enabled = true
http_port = 8547
requests_per_minute = 600
max_limit = 20
scan_blocks = 1000
allowed_origins = ["http://localhost:5173"]
cache_max_age_secs = 3600
```

Ports must be distinct and non-zero; bad values fail at config load. Use
`sc devnet start` (`tools/devnet/`) for a disposable regtest chain: add the
`[explorer]` table to its config to browse prefunded blocks/addresses.

## Try it

```powershell
bash tools/explorer/backend/curl-examples.sh
```

or see `curl-examples.sh` for single requests (blocks, search, tx, address,
events). `GET /health` is a chain-derived probe (no wall-clock field).

## Guarantees / non-guarantees

- Only GET routes exist; mutating methods return `405`. There is no write
  proxy and no key material in this surface.
- Repeated identical requests return byte-identical JSON (invariant #23).
- `txid` / block-hash / height search use O(1) point-gets (S3-P09). Address
  search is a bounded height scan until the S4-core-P07 indexer lands — every
  address hit carries `scan_truncated=true`.
- Events and receipts are **tip-only** (ADR-0024); historical ranges return
  empty pages marked `historical_available=false` / `receipt_available=false`.
- ABI and source-verification status are unavailable (tooling-side data) and
  reported as `abi=null`, `abi_available=false`, `verification_available=false`.
- CORS is an explicit allowlist; empty `allowed_origins` means no CORS headers.
