# AGENTS.md — Strangecoin Developer Guide

> **Read this once — it is auto-loaded.** Do **not** re-read `AGENTS.md` with the `read` tool; use `grep` on a specific line if needed.
> History (Stage 2–5 pin policies, DoD, determinism checklists, old statuses): `docs/dev/AGENTS_ARCHIVE.md`.
> Detailed pitfalls / test notes: `docs/dev/GOTCHAS.md`. Full crate/file map: `docs/dev/ARCHITECTURE_MAP.md`.

## Project Snapshot

- **Strangecoin** — Rust cryptocurrency, workspace **v5.0.0**, edition 2021. PoW blockchain (secp256k1, blake3, RocksDB).
- **Stage 5 COMPLETE** (annotated tag `v5.0.0-stage5`). Next: Stage 6 (research / formal verification). Mainnet is blocked by SCIP-0001 + BUG-S1-013/015 (do not assume mainnet-ready).
- Workspace crates: `strangecoin-core` (pure core, 0 I/O), `strangecoin-vm-wasm` (wasmi `=2.0.0`), `strangecoin-net` (Noise/gossip/compact/Erlay/ACP), `strangecoin-storage` (RocksDB), `strangecoin-mcp`, `strangecoin-api` (JSON-RPC/WS + explorer REST), `strangecoin-indexer` (GraphQL), `strangecoin-ui`, `strangecoin-wallet`, `strangecoin-sdk`, `strangecoin-cli`; monolith orchestrator in `src/`.
- Key docs: `analytics/BACKLOG.md` (current statuses), `analytics/prompt-stage5.md` (last closed backlog), `analytics/ROADMAP.md`, `analytics/ARCHITECT.md`, `docs/ADR/`, `docs/SCIP/`, `docs/spec/`, `docs/stage5/` (25 DoD/invariants/threat/residual docs), `docs/security/THREAT_MODEL.md` (v5.0), `Changelog.md`.

## Fast Workflow Rules (default — follow these first)

1. **Pick the minimum verification for the change** (do not default to full workspace):
   - docs/comments only → **no cargo**; only relevant checks (links, doc scripts, `python docs-site/generate.py --check` if docs-site touched);
   - one crate → `.\scripts\dev\cargo.ps1 check -p <crate>` + targeted tests (`test -p <crate> --lib` and/or `test -p <crate> --test <name>`);
   - cross-crate code → affected packages only;
   - `cargo test --workspace`, `cargo build --release`, repo-wide fmt — **only** when the prompt's КГ explicitly requires it or at verification/release gates, or the user asks.
2. **Fix loop**: fix first failure → rerun only the failing test/target → then the affected suite. Never re-run a green full suite after trivial/doc-only edits.
3. **Long-running commands**: launch background/detached and wait for completion once (one check). **Do not use `Start-Sleep` polling loops**; if polling is unavoidable, one combined check with interval ≥5 min. Redirect cargo output to a log (`cmd /c "... > target\x.log 2>&1"`) and read only the tail/errors. Never pipe cargo to `Select-Object -First N` (kills the process).
4. **Autonomy**: make the safest reasonable decision and record it in the prompt's «Решение»/FBP section instead of stalling. Use `question` only for genuine ambiguity, a risky/irreversible choice, or when the user explicitly asked to decide — always include a recommended default. Routine choices need no question.
5. **Context discipline**: `grep` before reading; read ranges (`offset`/`limit`), not whole large files; do not reread unchanged files; keep tool output bounded (logs + grep); use parallel `@explore` subagents for broad discovery; do not read `AGENTS.md` itself.
6. **Maintaining this file**: only point edits for durable rules; never rewrite the whole file; no stage history here; keep `AGENTS.md` ≤20 KB. Stage history goes to `docs/dev/AGENTS_ARCHIVE.md`, detailed pitfalls to `docs/dev/GOTCHAS.md`.

## Build & Test

**Windows host (mandatory):** use the wrapper — it sets `PATH` (`C:\msys64\mingw64\bin` first) and `CARGO_HOME=C:\rt\cargo_home` in one process:

```powershell
.\scripts\dev\cargo.ps1 <cargo args...>
# fallback raw preamble (same call!):
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"; $env:CARGO_HOME = "C:\rt\cargo_home"; cargo <...>
```

- Before long cargo cycles: `powershell -File scripts\dev\check-disk.ps1` (abort <40 GB free). If `target/` is large: `scripts\dev\prune-target.ps1 -Light`; never `cargo clean` casually (full cold rebuild).
- Never set `CC_*`/`AR_*`/`CFLAGS` env vars; never put shim dirs in `PATH`; keep `CARGO_HOME`/linker/rustflags constant within a session (any change invalidates fingerprints → cold rebuilds).
- Timing: targeted check usually seconds–minutes; `cargo test --workspace` ≈10–12 min (run chunks `-p <crate>` if needed); `cargo build --release` ≈30 min cold; `strangecoin-storage` first cold build ≈27–47 min (RocksDB C++), warm ~1–2 min.
- Common commands:

```powershell
.\scripts\dev\cargo.ps1 check -p strangecoin-core
.\scripts\dev\cargo.ps1 test -p strangecoin-core --lib
.\scripts\dev\cargo.ps1 test -p strangecoin --test net_gossip
.\scripts\dev\cargo.ps1 clippy -p <crate> --all-targets -- -D warnings
.\scripts\dev\cargo.ps1 fmt -p <crate> -- --check   # do not run rustfmt on src/lib.rs (recursively formats all mods)
```

- Node: `STRANGECOIN_WALLET_PASSWORD=... .\scripts\dev\cargo.ps1 run -- --headless`; GUI: `... run --features gui`. `net` is default-on; `--no-default-features` node builds are **not supported** (no P2P). `vm-wasm` default-on. `explorer` feature is opt-in (`--features explorer`).
- Fuzz local fallback: `.\scripts\dev\cargo.ps1 run --example canonical_decode_soak`; coverage-guided cargo-fuzz runs in CI only (not runnable on this Windows host).

## Architecture (compact)

- `crates/strangecoin-core/src/` — pure core, **0 I/O**: `types` (Block/Transaction/AccountState), `serialize` (canonical binary + blake3 + FORMAT_VERSION + receipts), `consensus` (chain_id, U256, retarget, MTP), `state/` (apply/unapply, sparse merkle, contract storage, witness), `economics/`, `governance/`, `abi/`, `chain_selector`, `address`, `escrow`, `vm/` traits, `error`.
- `crates/strangecoin-vm-wasm/src/` — WasmiExecutor, gas metering, 14 host functions, precompiles `0x01..0x07`, EscrowVault example.
- `crates/strangecoin-net/src/` — Noise XX/auth/transport, gossip (INV/GET_DATA/TX/BLOCK), compact blocks BIP152, Erlay, discovery/DNSSEC/ADDR, peer store/manager/pool/scoring/rate-limit, connection loop, sync, ACP (`feature acp`), shadow replay/compare.
- `crates/strangecoin-storage/src/` — `StorageEngine` trait, `schema` (`SCHEMA_VERSION=2`, key codec), `rocks` (`RocksDbEngine`, 7 CF), `pruning`, `snapshot`; dev tooling examples in storage crate.
- `crates/strangecoin-mcp/src/` — MCP server (tools/resources, signed envelopes, stdio + HTTP+SSE + opt-in streamable HTTP).
- `crates/strangecoin-api/src/` — JSON-RPC 2.0 `eth_*`/`sc_*` (HTTP+WS), `agent_*` methods, explorer REST (`feature explorer`).
- `crates/strangecoin-indexer/src/` — event-driven indexer + GraphQL/subscriptions (`[indexer]`).
- `crates/strangecoin-ui/src/` — professional UI (egui), backend seams, WCAG AA components/screens.
- `crates/strangecoin-wallet/src/`, `strangecoin-sdk/src/`, `strangecoin-cli/src/` — BIP39/44 HD keystore + Ledger seam; Rust SDK + TS/Python SDKs; `cargo strangecoin` tooling/templates.
- `src/` (monolith orchestrator) — `blockchain/` (facade, executor, state cache, witnesses), `storage/` (edge/codec/upgrade), `events`, `mempool`, `config`, `cli` (devnet, shadow, mcp-stdio), `api/`, `gui/` strangler, `faucet/`, `metrics/`, `indexer_bridge`, `network/` shim.
- `tools/` — explorer SPA, agent-console SPA, faucet SPA, metrics dashboard, devnet runbooks; `docs-site/`; `sdk/typescript`, `sdk/python`; `templates/contract/`.
- Detailed annotated tree: `docs/dev/ARCHITECTURE_MAP.md`.

## Critical Constraints & Invariants

- **0 I/O in `strangecoin-core`** (no fs/net/clock/RNG); VM via `VmExecutor` trait.
- **Canonical binary serialization** (blake3): serde_json only for config/API/tooling. ABI golden vectors (`tests/abi_roundtrip.rs`) are wire-format.
- **Consensus changes** require SCIP + activation height (post mainnet freeze). Pin policy: crypto/persistence/transport pins are exact `=` (`rocksdb =0.25.0`, `wasmi =2.0.0`, `snow =0.10.2`, etc.) — upgrade only via ADR/SCIP; crypto caret pins are protected by Dependabot ignore rules.
- **Secrets/keystore**: never passwords/keys in `config.toml`; wallet password via `STRANGECOIN_WALLET_PASSWORD`; Ed25519 P2P key in `keystore/node/` vs secp256k1 wallet in `keystore/wallet/` — never mix.
- **Lock order**: `blockchain` → `peer_manager` → `connection_pool` → `wallet`. Never call `BlockchainFacade` while holding `peer_manager`/`connection_pool` locks (deadlock); never hold wallet lock under blockchain write lock.
- **Logging**: `tracing` only (no `println!`). Network errors are `NetError`, not `StrangecoinError`.
- **Storage**: RocksDB at `storage.path` (default `./data/rocksdb`), 7 CF, schema v2; state values canonical binary; one-shot v1→v2 rewrite in `src/storage/upgrade.rs`; snapshot format v2; pruning via `[pruning]`/`[node] mode`; legacy LevelDB window closed (fail-closed on legacy dir; `.leveldb.bak` rollback).
- **State cache** rebuilt from chain on adoption (invariant #1); receipts/codes/total_work are derived, not persisted.
- **Honesty/FBP10**: no stage sections/prompts/trackers in `AGENTS.md`/`Changelog.md`/`README.md` before the artifact commit; `Stage complete` only via annotated tag; non-locally-verifiable facts (CI, fuzz, cosign, release) marked «not verified + reason»; all deviations recorded in prompt «Решение».
- **Tests**: integration in `tests/`, unit in crates; feature-gated tests need flags (`--features explorer|net|vm-wasm|mcp|gui`); network tests use `NETWORK_TEST_LOCK` + `network.json` next to test exe; block fixtures must carry canonical `hash`; temp DBs in system temp (not `target/`).
- Invariants/threat model: `docs/stage5/INVARIANTS_ENFORCED.md` (35/35), `docs/security/THREAT_MODEL.md` (v5.0), `docs/stage5/THREAT_MODEL_STAGE5.md` (V-61..V-66), `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`.
- Windows/gotcha details: `docs/dev/GOTCHAS.md` (must-know: `dlltool`/msys64, `CARGO_HOME` junction, gcc linker config, no parallel link storms — use `-j 2`, no `Select-Object` pipe, disk budget).

## Prompts, Commits, Docs

- Workflow for a prompt: read the prompt in `analytics/prompt-stageN.md` → disk preflight → implement → minimal verification per КГ (and only if needed, workspace tests) → update required artifacts/changelog per КГ → commit only if explicitly asked.
- **ADR before code** for architecture changes; **one prompt = one logical change set**; commit format `[S2-PNN]`/`[S3-PNN]`/`[S4-…]`/`[S5-…]` `<area>: <short description>`; commits/push as `Reider85 <reider85@users.noreply.github.com>`.
- Stage tags are immutable; hotfixes use a new tag. Annotated tag only after all КГ pass.
- Docs index: `analytics/BACKLOG.md`, `analytics/prompt-stage5.md`, `docs/stage5/STAGE5_SUMMARY.md`, `docs/ADR/`, `docs/SCIP/`, `docs/spec/`, `docs/spec/consensus.tla`, `docs/dev/{AGENTS_ARCHIVE,GOTCHAS,ARCHITECTURE_MAP}.md`.
- Historical Stage 2–4/5 DoD, pin tables, dependency maps, determinism checklists, old «Important Files» table: see `docs/dev/AGENTS_ARCHIVE.md` (do not load unless doing historical/verification work).
