# Strangecoin

**Production-grade Layer-1 blockchain in Rust for AI agents — MCP-native, ACP-native, Noise-encrypted P2P, WASM smart contracts, Erlay, JSON-RPC, HD wallet, devnet, indexer, faucet, professional UI.**

> **Full documentation lives here.** The repository root [`README.md`](../README.md) is a short landing page; this file is the complete, prompt-verified documentation.

![Strangecoin node session — professional UI (30 s demo)](../assets/strangecoin-demo.gif)

*30-second demo of the Stage 4 professional UI (`strangecoin-ui`): auth gate → node dashboard (live blocks, BIP-152 compact blocks, Erlay reconciliation) → wallet send → tx detail with witness proof → indexed ACP agent activity → settings with dark/light themes. A full-quality version: [`assets/strangecoin-demo.mp4`](../assets/strangecoin-demo.mp4).*

[![CI](https://github.com/Reider85/strangecoin/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/Reider85/strangecoin/actions/workflows/ci.yml)
[![Release](https://github.com/Reider85/strangecoin/actions/workflows/release.yml/badge.svg)](https://github.com/Reider85/strangecoin/actions/workflows/release.yml)
[![Nightly](https://github.com/Reider85/strangecoin/actions/workflows/nightly.yml/badge.svg?branch=master)](https://github.com/Reider85/strangecoin/actions/workflows/nightly.yml)
[![GitHub release](https://img.shields.io/github/v/release/Reider85/strangecoin?include_prereleases&label=version)](https://github.com/Reider85/strangecoin/releases)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](../LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.74%2B-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-green.svg)](#quick-start)
[![Testnet Only](https://img.shields.io/badge/status-testnet--only-FFB347)](../docs/SCIP/scip-0001-genesis-key-replacement.md)
[![AI-Agent Ready](https://img.shields.io/badge/AI--agent-MCP%20%7C%20ACP%20%7C%20JSON--RPC-blueviolet)](../docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md)
[![GitHub stars](https://img.shields.io/github/stars/Reider85/strangecoin?style=social)](https://github.com/Reider85/strangecoin/stargazers)
[![GitHub downloads](https://img.shields.io/github/downloads/Reider85/strangecoin/total?label=downloads)](https://github.com/Reider85/strangecoin/releases)

---

> **TESTNET-ONLY — BURNED GENESIS KEY** (`BUG-S0-015` / [SCIP-0001](../docs/SCIP/scip-0001-genesis-key-replacement.md))
>
> Strangecoin is currently **testnet-only**. The genesis allocation was historically controlled by a key derived from a **public** seed string — that key is **burned**. Do not send real value. Mainnet is impossible until SCIP-0001 replaces the genesis key with an offline-generated one.

---

## Table of contents

1. [What is Strangecoin?](#what-is-strangecoin)
2. [Built for AI agents](#built-for-ai-agents)
3. [What makes it different](#what-makes-it-different)
4. [Stage 4 — what shipped](#stage-4--what-shipped)
5. [Quick start](#quick-start)
6. [API surface and ports](#api-surface-and-ports)
7. [Testing](#testing)
8. [Architecture](#architecture)
9. [Prompt-by-prompt implementation coverage](#prompt-by-prompt-implementation-coverage)
10. [Roadmap](#roadmap)
11. [Documentation map](#documentation-map)
12. [Contributing](#contributing)
13. [License](#license)

---

## What is Strangecoin?

Strangecoin is a **full cryptocurrency written from scratch in Rust** — and **a cryptocurrency for AI agents**. It is not a fork of any existing coin: the address format (`rsc1` bech32), chain IDs, genesis block, consensus parameters, network protocol and improvement process are all native to this project.

The workspace is now **11 crates, ~95,000 lines of Rust, 1,453 passing tests (160 suites, S4 baseline)** spanning seven delivered stages: PoW consensus, a WASM virtual machine, Noise-encrypted P2P networking with Erlay, a RocksDB storage engine with stateless witnesses and snapshot sync — the complete developer and AI-agent surface (MCP server, ACP transport, `eth_*`/`sc_*`/`agent_*` JSON-RPC, Rust/TypeScript/Python SDK, one-command devnet, block explorer backend, testnet faucet, indexer with GraphQL, Prometheus metrics, professional 5-screen desktop UI) — and, as of Stage 5, the economy layer: SCIP on-chain signaling, tail emission activation, EIP-1559 fee market, threshold-encrypted mempool, account abstraction + live paymaster, staking types, fee/AA UI and agent-economy tooling.

## Built for AI agents

Strangecoin is engineered so that autonomous economic agents are first-class participants, not bolted-on consumers of a human wallet:

- **MCP (Model Context Protocol) server** — the node exposes itself as an [MCP](https://modelcontextprotocol.io) server over stdio + Noise-XX-over-HTTP/SSE (plus opt-in 2025-03-26 streamable HTTP at `/mcp/stream`), serving chain state as **11 tools** and **7 resources** (including `estimate_fee`, `fee_history`, `get_userop_status`, `paymaster_quote`, `submit_userop`, `chain://fees|userop|paymaster`) with Ed25519-signed JSON-RPC 2.0 responses. Any MCP-capable LLM (Claude, GPT, Gemini, open-weight via `mcp-cli`) reads on-chain state and submits transactions without a custom plugin. Run with `--mcp-stdio`. See [ADR-0029](../docs/ADR/0029-mcp-server.md) and [`docs/spec/mcp_server.md`](../docs/spec/mcp_server.md) v1.4.
- **ACP (Agent Communication Protocol)** — a signed wire message family on top of the Noise-authenticated P2P layer: `ACP_NEGOTIATE` (`0x0E`, quote request/response), `ACP_TASK` (`0x0F`, assign a task, references an on-chain escrow txid), `ACP_SETTLE` (`0x10`, release escrow), `ACP_REVOKE` (`0x11`, cancel and refund), plus third-peer gossip relay `0x1A` (opt-in `[acp] relay_enabled`). Escrow calldata codec + `EscrowVault` WAT example included; production settlement uses receipt-checked `RealEscrowVault` (AI-P08). See [ADR-0030](../docs/ADR/0030-acp-agent-communication-protocol.md), [ADR-0034](../docs/ADR/0034-relayed-acp.md) and [`docs/spec/acp_messages.md`](../docs/spec/acp_messages.md).
- **Agent identity = wallet identity** — secp256k1 EOA (same curve as MetaMask/Ledger), HD derivation `m/44'/1234'/…` (SLIP-44 coin type `1234` requested, see [`docs/SLIP44-registration.md`](../docs/SLIP44-registration.md)), BIP-39 mnemonics in English + a vendored Russian wordlist, key isolation (`OperatorKeystore` vs `AgentKeystore`), batched and sponsored txs. Offline signing: `cargo run -- wallet new|import|export-xpub|derive` and `--send --sign`. The Ledger HID path is feature-gated (`--features ledger`) and tested against a mock transport in CI — **not verified on physical hardware** ([ADR-0028 Amendment A](../docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md)).
- **Agent-native JSON-RPC** — 15 live `agent_*` methods (`agent_getSession`, `agent_signAndSubmitBatch`, `agent_getBatchReceipts`, `agent_estimateTaskCost`, `agent_getActivity`, `agent_sponsorTx`, `agent_acpSend`, …) on a loopback `:9002` listener with two-step challenge/signature session auth, TTL bound to chain height. `agent_sponsorTx` is live since Stage 5 (on-chain paymaster deposits, quota/rate/solvency floor, `postOp` gas-actual settlement, ADR-0032). See [ADR-0028 Amendment C](../docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md) and [`docs/spec/rpc_api.md`](../docs/spec/rpc_api.md).
- **Agent SDK (Rust + TypeScript + Python)** — `AgentWallet`, `McpClient`, `AcpClient`, `AgentClient` in Rust; a TypeScript package generated with `ts-rs` types (`npm install` without a Rust toolchain, locally unverified — `npm test` runs in CI); a pure-Python package with LangChain / AutoGen / CrewAI lazy wrappers. One-command regtest funding: `cargo strangecoin agent devnet`. Cookbook: [`examples/agent_cookbook/`](../examples/agent_cookbook). E2E proof: `tests/agents_three_party.rs::three_agent_acp_chain_settle` (A→B→C, two escrows settled on-chain).
- **Professional UI** — the legacy egui demo wallet is fully removed. `crates/strangecoin-ui/` ships a design-token system (7 hues × 10 shades), 14 components, i18n (en/ru/zh, 254 keys), a deterministic WCAG AA gate in light and dark, and 5 screens: **Wallet, Dashboard, Tx Detail, Agent Activity, Settings**. `src/gui/` is a thin `GuiApp`/`StranglerLauncher` (auth gate + backend wiring). See [ADR-0031](../docs/ADR/0031-professional-ui-replacement.md) and [`docs/spec/ui_professional.md`](../docs/spec/ui_professional.md).

## What makes it different

Most "learn blockchain" tutorials end at a 200-line `Block` struct. Strangecoin goes further and ships, in a single Cargo workspace:

- a **PoW blockchain** with persistent RocksDB storage, state pruning and snapshot sync
- a **tokio-driven P2P layer** — Noise XX handshake, gossip, BIP-152 compact blocks, Erlay reconciliation, peer scoring, token-bucket rate limiting
- an **in-protocol WASM virtual machine** (wasmi) with gas metering and 13 host functions
- **stateless validation** — `StateWitness` wire format + node light path
- an **MCP server + ACP transport + agent SDK + explorer + faucet + indexer** — the full AI-agent-native surface
- a **professional desktop UI** with an accessibility gate, plus comprehensive **ADR + SCIP governance trail** — every non-trivial decision is recorded

---

## Stage 4 — what shipped

Stage 4 (dev-experience + AI agents) core and extension tracks are **implemented and closed** (Changelog 4.0.0 Released, annotated tag `v4.0.0-stage4`, DoD 20/20). Highlights:

| Component | Crate / path | Details |
|---|---|---|
| JSON-RPC server | `crates/strangecoin-api/` | `eth_*` + `sc_*` on axum, HTTP `:8545` + WS `:8546`, `ChainBackend` over `BlockchainFacade`, EventBus-driven WS subscriptions, opt-in `[rpc]` config |
| Agent RPC | `crates/strangecoin-api/` | 14 live `agent_*` methods, loopback `:9002`, challenge/signature sessions, `ActivityIndex` (typed error `-32017` without indexer) |
| MCP server | `crates/strangecoin-mcp/` | 7 tools, 4 resources, Ed25519-signed responses, stdio + HTTP/SSE, `--mcp-stdio` |
| ACP transport | `crates/strangecoin-net/src/protocol/acp.rs` | Messages `0x0E`–`0x11` + relay `0x1A`, escrow calldata codec, replay protection, `RealEscrowVault` (AI-P08) |
| HD wallet | `crates/strangecoin-wallet/` | BIP-39 (en + ru), BIP-44 `m/44'/1234'/…`, xpub watch-only, AES-GCM/PBKDF2 keystore, offline CLI signing, feature-gated Ledger |
| SDK + CLI | `crates/strangecoin-sdk/`, `crates/strangecoin-cli/` | `cargo strangecoin new\|test\|deploy\|verify\|fuzz`, async `RpcClient`, `Wallet`/`InMemorySigner`, `ContractFactory`, `contract_abi!`, `devnet_core` |
| Devnet | `sc devnet start\|mine\|fork` | Isolated regtest node (network_id 3), loopback-only RPC, 10 deterministic accounts × 1000 SC, instant mining, commitment-verified fork-from-snapshot |
| Explorer backend | `crates/strangecoin-api/src/explorer/` | Read-only REST `:8547`, `/api/v1/{blocks,txs,addresses,contracts,events,search}`, cursor pagination, rate limiting, CORS allowlist, OpenAPI contract |
| Testnet faucet | `src/faucet/`, `tools/faucet/` | Dedicated HD hot wallet, `POST /fund` / `GET /status`, per-IP/per-address daily quotas in RocksDB, server-side captcha, `faucet fund-agent --count N`; mainnet config fails closed |
| Indexer + GraphQL | `crates/strangecoin-indexer/` | Separate RocksDB (node schema untouched), EventBus ingestion with idempotent reindex and reorg rollback, real ACP/batch/faucet activity, GraphQL `:8550` (`async-graphql 7.0.17`), TOML subgraph mapping |
| Metrics | `src/metrics_otel.rs` | Opt-in `[metrics]` Prometheus `/metrics` `:9595`, peer/mempool/chain/storage/RPC/MCP/ACP series, EventBus counters, `metrics-otel` tracing bridge, Grafana stub |
| Professional UI | `crates/strangecoin-ui/` | 5 screens, design tokens, 14 components, i18n en/ru/zh (254 keys), deterministic WCAG AA gate, headless backend seams |
| Agent SDK | `crates/strangecoin-sdk/`, `sdk/typescript/`, `sdk/python/` | `AgentWallet` / `McpClient` / `AcpClient` / `AgentClient`; TS via `ts-rs` types; Python with LangChain/AutoGen/CrewAI wrappers; agent cookbook + 3-agent e2e |

**Honest limitations** (recorded, never fabricated): receipts/logs are tip-only; historical calls are typed as unsupported; `agent_sponsorTx` and ACP production settlement (`RealEscrowVault`) are live; the TS/npm SDK tests and Pages/release dispatch are CI-only; the WAT contract template stands in for an unverified Rust→wasm32 binary path.

## Quick start

### Prerequisites

- Rust 1.74+ (edition 2021)
- Cargo (comes with Rust)
- OpenSSL development headers

### Build and run

```bash
git clone https://github.com/Reider85/strangecoin.git
cd strangecoin
cargo build --release

# Run the node (professional UI)
cargo run --release

# Run headless (server mode)
cargo run --release -- --headless

# Expose the node as an MCP server over stdio
cargo run --release -- --headless --mcp-stdio
```

### One-command devnet for agents

```bash
# regtest node, 10 pre-funded agent wallets, instant mining
cargo run --release --bin sc -- devnet start
cargo strangecoin agent devnet        # SDK shortcut with N funded agents
```

### Point an agent at the node

```bash
# Python (LangChain / AutoGen / CrewAI)
pip install ./sdk/python

# TypeScript (no Rust toolchain needed)
npm install ./sdk/typescript

# Rust
cargo add --path crates/strangecoin-sdk
```

Cookbook and runnable examples: [`examples/agent_cookbook/`](../examples/agent_cookbook). Devnet curl snippets: [`tools/devnet/curl-examples.sh`](../tools/devnet/curl-examples.sh). Faucet runbook: [`tools/faucet/`](../tools/faucet).

## API surface and ports

| Surface | Default port | Config | Notes |
|---|---|---|---|
| JSON-RPC HTTP (`eth_*`, `sc_*`) | 8545 | `[rpc] http_port` | axum, `docs/spec/rpc_api.md` |
| JSON-RPC WebSocket subscriptions | 8546 | `[rpc] ws_port` | EventBus-driven |
| Agent RPC (`agent_*`, 14 methods) | 9002 | `[rpc] agent_port` | loopback, challenge/signature auth, opt-in `agent_enabled` |
| Explorer REST (`/api/v1/…`) | 8547 | `[explorer]` | read-only, OpenAPI in `docs/spec/explorer_api.yaml` |
| Indexer GraphQL | 8550 | `[indexer]` | queries + WS subscriptions |
| Metrics (Prometheus `/metrics`) | 9595 | `[metrics]` | opt-in, `enabled=false` by default |
| MCP | stdio | `--mcp-stdio` | HTTP+SSE variant via Noise-XX |
| Faucet | loopback | `tools/faucet/` | `POST /fund`, `GET /status` |

## Testing

```bash
cargo test --workspace          # all tests (1,355+)
cargo test -p strangecoin-ui --features a11y-audit   # WCAG AA gate, all 5 screens, light+dark
cargo test --test agents_three_party                 # 3-agent ACP escrow e2e
cargo install cargo-fuzz && cargo +nightly fuzz run noise_handshake   # fuzzing (12 targets)
```

Fuzz targets cover the trust boundaries end-to-end: `noise_handshake`, `gossip_inv`, `compact_blocks_fill_up`, `erlay_reconciliation`, `acp_handler`, `mcp_determinism`, `jsonrpc_decode`, `canonical_decode`, `gas_metering`, `host_functions`, `storage_trie`, `differential_wasmi_vs_wasmtime`.

## Architecture

![Strangecoin layered architecture](../assets/architecture.png)

**Pure core, impure shell.** `strangecoin-core` has zero I/O — no `tokio`, no `std::net`, no `std::fs`, enforced by CI source-gates — so the consensus rules can be reasoned about, fuzzed, and embedded without dragging a runtime or a database with them. Every other crate is a thin shell that pulls from the core.

| Crate | Role |
|---|---|
| `strangecoin-core` | Pure consensus: PoW retargeting + MTP, fork choice, state trie, `StateWitness`, gas metering, WASM VM (wasmi, 13 host functions), blake3 / secp256k1 / bech32 |
| `strangecoin-net` | Noise XX (snow), ChaCha20-Poly1305 framing, Ed25519 `node_id`, HELLO capabilities, DNS seeds + ADDR gossip, INV announcements, BIP-152 compact blocks, Erlay (minisketch + mincut), token-bucket rate limiting, peer scoring + bans, ACP `0x0E`–`0x11` |
| `strangecoin-storage` | RocksDB column families, `KeyPrefix` schema + `SCHEMA_VERSION`, txid/height/contract indices, LevelDB→RocksDB migration, height-window pruning + archival mode, snapshot sync with commitment verification |
| `strangecoin-api` | JSON-RPC `eth_*`/`sc_*` + WS, `agent_*` server, Explorer REST |
| `strangecoin-mcp` | MCP server: 7 tools, 4 resources, signing, auth |
| `strangecoin-sdk` | Rust SDK: `RpcClient`, `Wallet`/`InMemorySigner`, `ContractFactory`, `AgentWallet`/`McpClient`/`AcpClient`, `devnet_core` |
| `strangecoin-cli` | `cargo strangecoin` CLI: `new` / `test` / `deploy` / `verify` / `fuzz` / `agent devnet` |
| `strangecoin-wallet` | HD wallet: BIP-39/44, keystore, xpub, offline signing, Ledger (feature) |
| `strangecoin-indexer` | EventBus-driven RocksDB index + GraphQL + TOML subgraphs |
| `strangecoin-ui` | Professional egui UI: 5 screens, tokens, 14 components, i18n, a11y gate |
| `strangecoin-vm-wasm` | WASM smart contracts (wasmi) |

`src/` hosts the binary and orchestration: `BlockchainFacade`, mempool, network interface, config, governance, faucet service, devnet core, metrics exporter, and the thin `GuiApp`/`StranglerLauncher`.

## Prompt-by-prompt implementation coverage

The stage prompts live in [`analytics/`](.). Status below is verified against the code (crate/file paths are real), not aspirational.

### Stage 2 — network maturity (`prompt-stage2.md`, S2-P01…S2-P24)

| Prompts | Scope | Status | Where |
|---|---|---|---|
| S2-P01–P04 | ADR-0020 Noise, ADR-0021 Erlay, ADR-0022 peer scoring, ADR-0023 rate limiting | Done | `docs/ADR/0020…0023`, `crates/strangecoin-net/` |
| S2-P05–P06 | `crates/strangecoin-net/` workspace + strangler migration of `network/*` | Done | `crates/strangecoin-net/` |
| S2-P07–P09 | Noise XX handshake (snow), ChaCha20-Poly1305 framing, Ed25519 `node_id` | Done | `crates/strangecoin-net/src/noise/` |
| S2-P10–P12 | HELLO capabilities, peer discovery (seeds + DNSSEC + ADDR gossip), peer_store / manager / pool split | Done | `crates/strangecoin-net/src/protocol/hello.rs`, `src/peer/` |
| S2-P13–P15 | Gossip INV, BIP-152 compact blocks, Erlay reconciliation (minisketch + mincut + fallback) | Done | `crates/strangecoin-net/src/gossip/` |
| S2-P16–P17 | Token-bucket rate limiting, peer scoring + ban expiry | Done | `crates/strangecoin-net/src/rate_limiter.rs`, `src/peer/` |
| S2-P18–P19 | Deprecated message cleanup, async migration to tokio | Done | `crates/strangecoin-net/src/` |
| S2-P20 | Shadow network replay tooling (optional) | Done (tooling) | `scripts/` |
| S2-P21–P24 | 4 new fuzz targets, Stage 2 e2e tests, invariant regression, tag `v2.0.0-stage2` | Done | `fuzz/`, `tests/`, release |

### Stage 3 — storage and scalability (`prompt-stage3.md`, S3-P01…S3-P15)

| Prompts | Scope | Status | Where |
|---|---|---|---|
| S3-P01–P03 | ADR-0024 storage schema, ADR-0025 state pruning, ADR-0026 snapshot sync | Done | `docs/ADR/0024…0026` |
| S3-P04–P06 | `crates/strangecoin-storage/`, `KeyPrefix` + schema versioning, `RocksDbEngine` | Done | `crates/strangecoin-storage/src/{schema,rocks}.rs` |
| S3-P07–P08 | Monolith migration to storage crate, LevelDB→RocksDB migration, rusty-leveldb removed | Done | `crates/strangecoin-storage/src/`, `examples/migrate_leveldb.rs` |
| S3-P09 | Indices: txid→(height,index), height→hash, contract→storage_root | Done | `crates/strangecoin-storage/src/schema.rs` |
| S3-P10 | Batch validation microbench + crash-recovery suite + cache hardening | Done | `crates/strangecoin-storage/` |
| S3-P11 | Stateless validation: `StateWitness` wire format + node light path + e2e | Done | `crates/strangecoin-core/src/state/witness.rs` |
| S3-P12 | State pruning: height-window + archival mode + expiry markers | Done | `crates/strangecoin-storage/src/pruning.rs` |
| S3-P13 | Snapshot sync: export/import CLI + commitment verification + new-node sync test | Done | `crates/strangecoin-storage/src/snapshot.rs` |
| S3-P14–P15 | Invariant regression, threat model, Changelog 3.0.0, tag `v3.0.0-stage3` | Done | release |

### Stage 4 — dev-experience + AI agents (`prompt-stage4.md`, S4-core-P01…P08, AI-P05/P06, UI-P01…P05)

| Prompts | Scope | Status | Where |
|---|---|---|---|
| S4-core-P01 | JSON-RPC 2.0 server (`eth_*` + `sc_*`) wired into the node | Done | `crates/strangecoin-api/`, `docs/spec/rpc_api.md` |
| S4-core-P02 | HD wallet BIP-39/44 + SLIP-44 coin type + CLI wallet commands + Ledger feature | Done | `crates/strangecoin-wallet/`, `docs/SLIP44-registration.md` |
| S4-core-P03 | `cargo-strangecoin` SDK + core lib | Done | `crates/strangecoin-sdk/`, `crates/strangecoin-cli/`, `docs/spec/sdk.md` |
| S4-core-P04 | Local devnet (anvil-analog) + instant mining + fork | Done | `sc devnet …`, `docs/spec/devnet.md`, `tools/devnet/` |
| S4-core-P05 | Block explorer backend (read API + events) | Done | `crates/strangecoin-api/src/explorer/`, `docs/spec/explorer_api.yaml` |
| S4-core-P06 | Testnet faucet (service + rate limit + captcha) | Done | `src/faucet/`, `docs/spec/faucet.md` |
| S4-core-P07 | Indexer + GraphQL + agent-activity indexing | Done | `crates/strangecoin-indexer/`, `docs/spec/indexer.md` |
| S4-core-P08 | Metrics (Prometheus) + OpenTelemetry tracing | Done | `src/metrics_otel.rs`, `docs/spec/metrics.md` |
| AI-P05 | Agent SDK (Rust + TS + Python) + agent devnet + 3-agent e2e | Done | `crates/strangecoin-sdk/`, `sdk/`, `tests/agents_three_party.rs` |
| AI-P06 | Live wiring of `agent_*` JSON-RPC into the node (honesty closeout) | Done | `crates/strangecoin-api/src/`, `tests/agent_rpc.rs` |
| UI-P01–P05 | ADR-0031 + design system + 5 egui screens + strangler closeout + a11y audit | Done | `crates/strangecoin-ui/`, `docs/spec/ui_professional.md` |

**Closed in `prompt-stage4.md`**: `AI-P07` MCP hardening, `AI-P08` real EscrowVault settlement, `AI-P09` ACP/MCP SDK bindings, `S4-ui-P01`…`P04` web explorer SPA / Agent Console / faucet web UI / design system 2.0, `S4-res-P01`…`P04` snapshot sync P2P wire / witness relay / stateless VM verification / ops packaging, `S4-VER-P01`/`P02` invariant regression + DoD verification for the `v4.0.0-stage4` tag. Evidence: [`docs/stage4/STAGE4_SUMMARY.md`](../docs/stage4/STAGE4_SUMMARY.md), [`analytics/BACKLOG.md`](BACKLOG.md) §4 and the Changelog 4.0.0 section.

## Roadmap

### Stage 2 — Network maturity: DONE (`v2.0.0-stage2`)
- [x] Noise XX transport, Ed25519 node identity, HELLO capabilities
- [x] Peer discovery, gossip, BIP-152 compact blocks, Erlay reconciliation
- [x] Rate limiting, peer scoring, 4 network fuzz targets

### Stage 3 — Storage and scalability: DONE (`v3.0.0-stage3`)
- [x] RocksDB storage engine, schema versioning, LevelDB migration removal
- [x] Indices (txid / height / contract), stateless validation witnesses
- [x] State pruning + archival mode, snapshot sync with commitments

### Stage 4 — Dev-experience + AI agents: DONE (`v4.0.0-stage4`)
- [x] JSON-RPC (`eth_*`, `sc_*`, `agent_*`), MCP server, ACP transport
- [x] HD wallet, Rust/TS/Python SDK, `cargo strangecoin`, one-command devnet
- [x] Explorer backend, testnet faucet, indexer + GraphQL, Prometheus metrics
- [x] Professional UI: 5 screens, design system, WCAG AA, i18n en/ru/zh
- [x] Residual + verification tracks: `S4-res-P01…P04`, `S4-VER-P01/P02`, `AI-P07…P09`, web UI (`S4-ui-P01…P04`) — DoD 20/20, tag `v4.0.0-stage4`

### Stage 5 — Advanced features: DONE (`v5.0.0-stage5`)
- [x] SCIP on-chain signaling + activation registry (SCIP-0003..0007), tail emission activation (SCIP-0004)
- [x] EIP-1559 fee market (burn + tip, invariant #20/#31), threshold-encrypted mempool (SCIP-0005, v1 trusted key holder)
- [x] Account abstraction (SCIP-0006: UserOp v1, EntryPoint `0x08`, isolated pool, opt-in bundler) + real paymaster (`agent_sponsorTx`, ADR-0032)
- [x] Staking infrastructure skeleton (SCIP-0007, `pos_active: false`), fee/AA UI + agent-economy (MCP 11 tools / 7 resources, ACP relay `0x1A`, multi-node devnet)
- [x] Verification: 35/35 invariants, threat model v5.0, DoD 11/11 (`docs/stage5/STAGE5_SUMMARY.md`)

### Stage 6+ — Research and production
- [ ] TLA+ formal verification, ZK-VM integration
- [ ] Mainnet launch (gated behind [SCIP-0001](../docs/SCIP/scip-0001-genesis-key-replacement.md))

## Documentation map

- Specs: [`docs/spec/`](../docs/spec) — `rpc_api.md`, `mcp_server.md`, `acp_messages.md`, `sdk.md`, `devnet.md`, `explorer_api.md` (+ OpenAPI yaml), `faucet.md`, `indexer.md`, `metrics.md`, `ui_professional.md`, `agent_integration.md`, `consensus.tla`
- ADRs: [`docs/ADR/`](../docs/ADR) — ADR-0020…0042 cover Stage 2–5 decisions
- SCIPs: [`docs/SCIP/`](../docs/SCIP) — protocol-level changes (genesis key replacement, state-root enforcement, Stage 5 activations SCIP-0003…0007)
- Process analytics: [`analytics/`](.) — stage prompts, retros, bugfix logs, backlog, roadmap
- Governance context: [`AGENTS.md`](../AGENTS.md), [`ECONOMICS.md`](../ECONOMICS.md), [`Changelog.md`](../Changelog.md)

## Contributing

We welcome contributions! Please see the [Contributing Guidelines](../CONTRIBUTING.md).

1. Fork the repository
2. Create a feature branch (`git checkout -b feature/amazing-feature`)
3. Make your changes, add tests
4. Ensure all tests pass (`cargo test --workspace`)
5. Commit (`git commit -m 'feat: add amazing feature'`) and open a Pull Request

Follow the [commit message format](../CONTRIBUTING.md#commit-messages), update documentation for new features, and join the [Discussions](https://github.com/Reider85/strangecoin/discussions).

---

## Star history

[![Star History Chart](https://starchart.cc/Reider85/strangecoin.svg?variant=adaptive)](https://starchart.cc/Reider85/strangecoin)

## Support

- **Documentation**: [GitHub Pages](https://reider85.github.io/strangecoin/)
- **Issues**: [GitHub Issues](https://github.com/Reider85/strangecoin/issues)
- **Discussions**: [GitHub Discussions](https://github.com/Reider85/strangecoin/discussions)
- **Security**: [Security Policy](../SECURITY.md)

## License

Licensed under the **Apache License, Version 2.0**. See [LICENSE](../LICENSE) for the full text.

> The Apache-2.0 license covers the **source code**. It does **not** grant any right to operate a mainnet — the genesis key is burned, and mainnet is gated behind [SCIP-0001](../docs/SCIP/scip-0001-genesis-key-replacement.md).

## Acknowledgements

Strangecoin stands on the shoulders of many open-source projects:

- **[Rust](https://www.rust-lang.org/)** & **[tokio](https://tokio.rs)** async runtime
- **[egui / eframe](https://github.com/emilk/egui)** — the GUI framework behind the professional UI
- **[snow](https://github.com/mcgoo/snow)** (Noise Protocol) & **[minisketch](https://github.com/sipa/minisketch)** (Erlay set reconciliation)
- **[wasmi](https://github.com/wasmi-labs/wasmi)** — in-protocol WASM VM
- **[RocksDB](https://rocksdb.org/)** via rust-rocksdb — storage engine
- secp256k1, blake3, aes-gcm, pbkdf2 — cryptographic primitives
- Bitcoin's P2P protocol design and BIP-style improvement proposals

Protocol design decisions are recorded as ADRs under [`docs/ADR/`](../docs/ADR) and as SCIPs under [`docs/SCIP/`](../docs/SCIP).

---

*Built with Rust, blake3, secp256k1, wasmi, Noise, MCP, ACP, and a refusal to ship "almost."*

**Star it · Fork it · Try to break it · Point your agents at it.**

If Strangecoin helped you learn or build, please [star the repo](https://github.com/Reider85/strangecoin/stargazers) — it really helps.
