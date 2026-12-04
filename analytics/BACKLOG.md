# BACKLOG.md — Сквозной бэклог Strangecoin (AI/UI + cross-stage carry-over)

**Версия:** 1.0
**Дата создания:** 2026-11-04
**Владелец:** Strangecoin maintainer
**Источник:** `analytics/prompt-stage3.md` §8..§14 (extension prompts `AI-P01`..`AI-P05`, `UI-P01`..`UI-P05`), `analytics/ROADMAP.md` §«Этап 4» (расширенный), `analytics/ARCHITECT.md` §19 (AI Agent orientation).
**Связанные ADRs:** [ADR-0028](../docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md), [ADR-0029](../docs/ADR/0029-mcp-server.md), [ADR-0030](../docs/ADR/0030-acp-agent-communication-protocol.md), [ADR-0031](../docs/ADR/0031-professional-ui-replacement.md).
**Связанные specs:** [`docs/spec/agent_integration.md`](../docs/spec/agent_integration.md), [`docs/spec/mcp_server.md`](../docs/spec/mcp_server.md), [`docs/spec/acp_messages.md`](../docs/spec/acp_messages.md), [`docs/spec/ui_professional.md`](../docs/spec/ui_professional.md), [`docs/spec/rpc_api.md`](../docs/spec/rpc_api.md) (S4-core-P01).

**Назначение:** single source of truth для AI-agent-track и professional-UI-track work items. До этого патча «бэклог Stage 3» жил в `ROADMAP3.md` (referenced в `prompt-stage3.md` §0 Замечание про BACKLOG3.md), «бэклог Stage 4» — в `ROADMAP.md` §«Этап 4» (de-facto). Теперь AI/UI work items живут здесь для traceability.

**Conventions:**
- Status: `queued` (not started) / `in-progress` (assigned, working) / `blocked` (dependency) / `done` (closed, commit linked) / `deferred` (Stage 5+ carry-over).
- Owner: GitHub handle или `unassigned`.
- ETA: YYYY-MM-DD или `--` (unknown).
- Priority: `P0` (blocker) / `P1` (high) / `P2` (medium) / `P3` (low).

---

## 1. Active work items (in-progress / queued)

| ID | Title | Status | Owner | ETA | Priority | Depends on | ADR | Spec |
|----|-------|--------|-------|-----|----------|------------|-----|------|
| (none) | — | — | — | — | — | — | — | — |

AI-P05 закрыт 2026-12-04 — см. §4. Следующие work items AI-трека — AI-P06..AI-P09 (`analytics/prompt-stage4.md`).

**Зависимости (карта):** см. `prompt-stage3.md` §8.2 и `prompt-stage4.md` §1.

---

## 2. Next up (after current 10 prompts)

| ID | Title | Stage | Notes |
|----|-------|-------|-------|
| (Stage 4 core) | JSON-RPC eth_* + SDK core + devnet + explorer + faucet + indexer + metrics | 4 | Из оригинального ROADMAP.md «Этап 4» (не extension); parallel track к AI/UI (`eth_*` закрыт P01, HD wallet закрыт P02, SDK закрыт P03, devnet закрыт P04) |
| ~~S4-core-P08~~ | ~~Metrics (Prometheus)~~ — done 2026-12-03, see §4 | 4 | Closed by `[S4-core-P08]`; all Stage 4 core prompts done |

---

## 3. Blocked

| ID | Title | Blocked on | Notes |
|----|-------|------------|-------|
| (none) | — | — | AI-P05 unblocked and closed 2026-12-04; remaining items are queued in `analytics/prompt-stage4.md` |

---

## 4. Done (closed prompts)

| ID | Title | Commit | Close date | Notes |
|----|-------|--------|------------|-------|
| AI-P05 | Agent SDK (Rust/TS/Python) + agent devnet + 3-agent ACP e2e | `[AI-P05]` (this commit) | 2026-12-04 | ADR-0028 Amendment B: `ts-rs =12.0.1` dev-codegen (committed `.ts`), pure-Python runtime (no pyo3, LangChain/AutoGen/CrewAI lazy wrappers); Rust SDK `AgentWallet`/`McpClient` (stdio + Noise HTTP+SSE, signed envelope verify)/`AcpClient` (signed envelopes + injected wire)/`AgentClient` (typed `NotAvailable` until AI-P06); `cargo strangecoin agent devnet --agents N --fund SC` (one in-process regtest chain, N agent identities funded with real crafted tx, JSONL bootstrap), `tools/devnet/agent/`, `examples/agent_cookbook/`. `tests/agents_three_party.rs`: A→B→C with two real on-chain escrows via SDK-built envelopes + chain-backed test settlement adapter. FBPs: gate §3 #4 (AI-P08) deferred by operator decision — production `NoopEscrowVault` until AI-P08, e2e uses test adapter; one chain + N agents instead of N isolated P04 RPC nodes (multi-node P2P devnet is Stage 5+); TS `npm test` CI-only (no Node.js on host); sponsor and TS/Python ACP relay are typed stubs; SLIP-44 not submitted. Specs `docs/spec/sdk.md` §11, `devnet.md` §9, `agent_integration.md` §7 |
| S4-core-P08 | Metrics (Prometheus + OTel bridge) | `[S4-core-P08]` (this commit) | 2026-12-03 | Opt-in `[metrics]` (default off, port 9595) Prometheus `/metrics` over axum: peer/mempool/chain-tip/block-time/gas/storage CF + cache gauges, EventBus counters (blocks/reorg/tx/RBF/mining/state), RPC (`execute_one`) + MCP (`handle`) + ACP (`AcpMetricsSink`) request counters and latency histograms, sync rounds, indexer cursor. Honest markers: `faucet_available=0` (separate process), `tip_lag_available=0` (remote height discarded), `indexer_available=0` when indexer off; no per-method labels and no fabricated percent. Opt-in `metrics-otel` feature: `tracing-opentelemetry =0.32.0` layer + `opentelemetry/sdk =0.31.0` with a local span exporter (debug + bounded ring), no remote collector (FBP-6 in `docs/spec/metrics.md`). Pins below latest because five crates pin `tracing =0.1.41` (FBP-2). Tests: `src/metrics` unit (deterministic exposition + counters), `src/metrics_otel` span-export unit, `src/config.rs` defaults/validation, root `tests/metrics.rs` e2e (live node GET /metrics + 405 on POST). Spec `docs/spec/metrics.md`, Grafana stub `tools/metrics/dashboard.json` |
| S4-core-P07 | Indexer (`crates/strangecoin-indexer/`) + GraphQL + agent activity | `[S4-core-P07]` (this commit) | 2026-12-03 | Separate RocksDB at `[indexer] path` (ADR-0024 Amendment B — no node `SCHEMA_VERSION` bump); EventBus-driven ingest via `IndexerEvent` seam + `IndexerChainView` over `ChainBackend`; idempotent reindex + S3-P09 Phase A/B reorg rollback in one batch; ACP activity exported through new net `AcpActivitySink` → `NodeEvent::AcpActivity` (2-agent e2e), one-signature batches via `core::batch` decoding, faucet transfers by hot-wallet address, sponsor tx honest no-row; `agent_getActivity` switched from hardcoded fixture to `ActivityIndex`/`IndexerActivityClient` with typed unavailable error (live JSON-RPC wiring — AI-P06); GraphQL `=7.0.17` + axum bridge, opt-in `[indexer]` listener (8550) with WS subscriptions; declarative TOML subgraph mapping; `docs/spec/indexer.md` §8 FBP 1–8. Tests: crate unit (schema/subgraph/graphql snapshot) + root `tests/indexer.rs` (EventBus idempotency, reorg, 2-agent ACP → activity, batch) |
| S4-core-P06 | Testnet faucet (service + rate limit + captcha + agent mode) | `[S4-core-P06]` (this commit) | 2026-12-02 | Standalone `faucet` binary (`src/faucet/` + `tools/faucet/`): dedicated HD hot wallet (separate mnemonic, env secrets, balance-floor alert), UTC-day 1 req/IP + 1 req/address persistent quotas in a dedicated RocksDB (`Cf::Meta`, `faucet/` prefix), server-side captcha with honest `captcha_required=false` dev flag, `POST /fund` → txid + `GET /status` on loopback, and `faucet fund-agent --count N` → N agent HD keystores + JSONL `{agent_id,address,txid}` for AI-P05. chain_id 2/3 only — mainnet config fails closed at load and per request. FBPs (loopback-only HTTP client / no TLS dep, RocksDB store instead of sqlite, agent-mnemonic semantics, no `sc faucet` alias, `init-wallet` helper, captcha before quota) in `docs/spec/faucet.md` §6. Tests: `tests/faucet.rs` real devnet e2e (200 → 429, `/status`, 3 agent records) + unit suites in `src/faucet/{config,rate_limit,captcha,ledger,http,hot_wallet,agent,api,mod}.rs`. Spec `docs/spec/faucet.md` + runbook `tools/faucet/` |
| S4-core-P05 | Block explorer backend (read-only REST + search + events) | `[S4-core-P05]` (this commit) | 2026-12-02 | Feature `explorer` in `crates/strangecoin-api/` (opt-in root feature, `[explorer]` loopback listener on 8547): 8 GET routes over `ChainBackend` (blocks/txs/addresses/contracts/events/search/health), deterministic cursor pagination + injected-clock token bucket + explicit CORS allowlist + honest cache headers; write methods → 405. Search by txid/hash/height = O(1) S3-P09; no S4-core-P07 indexer → address search bounded `scan_blocks` window (`scan_truncated`, `address_index_available=false`), events/receipts tip-only (ADR-0024), ABI/source-verification unavailable (`abi_available=false`) — FBPs in `docs/spec/explorer_api.md` §6. Tests: `explorer_rest.rs` (4: byte-identical pagination, golden search + counting-backend O(1) proof, deterministic rate limit, 405/cache/honesty) + `explorer_openapi_sync.rs` (2: code ↔ OpenAPI sync; CI step added, CI-run locally unverifiable) + config tests. OpenAPI 3.0.3 `docs/spec/explorer_api.yaml`; runbook `tools/explorer/backend/`. No new ADR (precedent `rpc_api.md`) |
| S4-core-P04 | Local devnet (anvil-аналог): `src/cli/devnet.rs` + root `devnet_core` + `tools/devnet/` | `[S4-core-P04]` (this commit) | 2026-12-02 | `sc devnet start|mine|fork`: isolated regtest RPC-only process (no P2P/sync/PoW/GUI), 10 deterministic DEVNET ONLY accounts × 1000 SC (one synthetic grant block at height 1 with injected timestamp), `sc_devnetMine` as a **defaulted** `ChainBackend` method (ordinary nodes answer `-32044`), instant mining via `craft_block_at` with `timestamp = height × 1s`, commitment-verified `--fork-from-snapshot` (network_id 3 only, honest no-mainnet-fork). Thin `sc` bin alias; shared `devnet_core` in root + SDK wrapper (separate crate would cycle — FBP 4). FBPs: no `--automine`, delta=1s, docker-compose illustrative/unverified, release signing of extra bin deferred to S4-res-P04. Tests: `tests/devnet_e2e.rs` (4 КГ), SDK 3 new + API 2 new + CLI/devnet unit. Spec `docs/spec/devnet.md` §7 |
| S4-core-P03 | `crates/strangecoin-sdk/` + `crates/strangecoin-cli/` (`cargo-strangecoin`) + `templates/contract/` | `[S4-core-P03]` (this commit) | 2026-12-01 | Rust SDK over the P01 JSON-RPC surface: async `RpcClient` (13 `eth_*` reads + 4 `sc_*` + writes + WS `eth_subscribe`, hand-rolled HTTP/1.1 — no reqwest), `Wallet` over P02 HD keystore + `InMemorySigner` (reuses `strangecoin_wallet::Signer`), `ContractFactory` (create/call/sign/submit, `eth_getCode` verify with blake3 digests), `contract_abi!`/`generate_rust_client` (macro_rules, no proc-macro crate), `devnet_core` (tempdir RocksDB + deterministic DEV mnemonic + injected timestamp via new public `test_support::craft_block_at`; P04 closed 2026-12-02 and now shares this module — FBP-1). CLI: `new/test/deploy/verify/fuzz`; embedded self-contained template; `fuzz` honest "cargo-fuzz unavailable" exit 3 + deterministic `--soak` (wasm32 target не установлен — FBP-5). Tests: SDK 6 + CLI 3 + root `tests/sdk_e2e.rs` (real node, deploy→mempool, replay `-32042`). Spec `docs/spec/sdk.md` §10 фиксирует 8 FBP; без нового ADR (прецедент `rpc_api.md`) |
| S4-core-P02 | `crates/strangecoin-wallet/`: BIP-39/44 HD wallet + SLIP-44 draft + CLI + Ledger | `[S4-core-P02]` (this commit) | 2026-12-01 | en mnemonics via pinned `bip39 =2.2.2`, ru via vendored Trezor wordlist (SHA-256 `6d2a9884…`, NFKD), `bip32 =0.5.3` k256 backend with 32-byte bridge to rust-secp256k1, paths `m/44'/1234'/account'/change/index` + agent/session (`SHA256` → u31), xpub watch-only (hardened rejected). AES-GCM/PBKDF2 HD keystore (v2.0) with import/export-xpub/change-password/rotate-session, mnemonic stdin-only + `Debug` redacted. CLI `wallet new|import|export-xpub|derive`, `--balance`, `--send --sign` (prints `0x<signed canonical bytes>`), `--mine-once`, `--change-password`, `--config` override. Ledger feature `ledger`: real `ledger-transport =0.11.0` + `ledger-transport-hid =0.11.0`, APDU path/sign, mock `ApduTransport` in CI; **hardware not verified**. `tests/cli_wallet.rs` full subprocess e2e: spawned node with `[rpc] enabled --headless`, real HTTP `eth_sendRawTransaction` accepts CLI tx + replay `-32042`; wallet crate 7 golden/proptest/keystore/ledger tests. ADR-0028 Amendment A + `docs/SLIP44-registration.md` draft; FBP: AI-P01 fixed the pin *decision*, P02 resolved versions because S4-core-P04 depends on HD; AI-P05 does not redefine them |
| S4-core-P01 | `crates/strangecoin-api/`: JSON-RPC 2.0 server (`eth_*` + `sc_*`) + node wiring | `[S4-core-P01]` (this commit) | 2026-12-01 | HTTP `/rpc` + WS `/ws` on axum `=0.8.9` (hand-rolled JSON-RPC codec, exact pins), `ChainBackend` seam implemented for `BlockchainFacade`, 10 `eth_*` read + 2 write + 4 `sc_*` methods, EventBus-driven `eth_subscribe` (no polling), deterministic token bucket + connection budget, opt-in `[rpc]` config + `--headless` flag. Honesty: tip-only receipts/logs, historical calls typed `-32044`, `sc_getValidatorSet` reports PoW-only, `eth_sendTransaction` → `SigningNotSupported`. `tests/rpc_{eth_read,send_raw,subscribe,rate_limit}.rs` (17 green) + fuzz target `jsonrpc_decode` (nightly matrix #12); spec `docs/spec/rpc_api.md` §11 records FBPs (port-of-token-bucket, wiring in `lib.rs`, loopback-only) |
| UI-P05 | Agent activity feed + settings + a11y audit + strangler closeout + Changelog 4.0.0 | `[S4-UI-P05]` (this commit) | 2026-11-27 | `crates/strangecoin-ui/src/screens/agent_activity/{mod,feed,filter}.rs` + `settings/{mod,network,peers,keystore,config,mcp,acp}.rs` replace the UI-P02 mocks; new `AgentActivityBackend` / `SettingsBackend` seams + deterministic mocks in `backend.rs`; in-process adapters in `src/api/mod.rs` derive activity from local chain/mempool and mark indexer/ACP/paymaster rows as explicit stubs; launcher closeout removes `WalletApp`/`MigrationPhase`/legacy handlers — `GuiApp` + `StranglerLauncher` remain as thin launcher with real adapters and auth gate; 52 new i18n keys × en/ru/zh (254 total); `tests/screens/{agent_activity,settings}_a11y.rs` + `[[test]]` targets; manual WCAG items in `docs/spec/ui_professional.md` §7.4.1; `Changelog.md` 4.0.0 (Unreleased), no tag. Deviations in ADR-0031 Amendment E |
| AI-P04 | Agent JSON-RPC surface (12 `agent_*` methods) | `a7a6c34` / `578d1e4` (code landed, backlog status backfilled) | 2026-11-24 | `crates/strangecoin-api/`: 12 `agent_*` methods, session/challenge auth, permission matrix, batch codec + `BatchExecutor` example. Honesty: `agent_getActivity` and several methods still return hard-coded data and the server is not wired into the node — UI-P05 adapter does not consume them as live telemetry |
| UI-P04 | Node operator dashboard + transaction detail (receipts / witness proofs) | `[S4-UI-P04]` (this commit) | 2026-11-26 | `crates/strangecoin-ui/src/screens/dashboard/{mod,peers,sync,mempool,blocks}.rs` + `screens/tx_detail/{mod,overview,receipt,witness,events}.rs` replace the UI-P02 mock files; new `DashboardBackend` / `TxDetailBackend` seams + deterministic mocks in `src/backend.rs`; in-process adapters in `src/api/mod.rs` over `BlockchainFacade` + `PeerManager` (`all_peers_sorted()` added); `StranglerLauncher` owns one `EventBus` receiver and folds ≤64 events/frame into an `EventDigest` (push-invalidation via `ctx.request_repaint()`); History row → Tx Detail navigation preserved; 52 new i18n keys × en/ru/zh (204 total); `tests/screens/{dashboard,tx_detail}_a11y.rs` + `[[test]]` targets; ADR-0031 Amendment D records honesty deviations (receipt tip-only, block-level witness + lazy Verify, gas/RBF/queue/capability fields reported empty, sync state derived from digest). Deviations in ADR-0031 Amendment D |
| UI-P03 | Wallet screen migration (send / history / contracts) + strangler launcher | `[S4-UI-P03]` (this commit) | 2026-11-26 | `crates/strangecoin-ui/src/backend.rs` (`WalletBackend` seam + `MockWalletBackend`) + `src/screens/wallet.rs` (3 tabs on real data, typed `Table` cells, filter/pagination, ABI viewer, honest batch refusal) + `src/api/mod.rs` (in-process `InProcessWalletBackend` over `BlockchainFacade`; Stage-0 placeholder filled) + shared read-only VM path extracted into `src/blockchain/read_only.rs` (MCP + wallet) + `Typed cell_renderer` on `Table<T>` + 18 new i18n keys × en/ru/zh (152 total) + `tests/screens/wallet_a11y.rs` + `tests/wallet_backend.rs`; launcher active by default (Phase3) with real mining sender. Deviations in ADR-0031 Amendment C: no `eth_*` HTTP server exists (AI-P04 queued), so JSON-RPC names stay as a trait seam; fee=0 until Stage 5; batch = `NotImplemented`; ABI empty until indexer S4-core-P07; legacy `WalletApp` kept as rollback fallback until UI-P05 |
| AI-P03 | ADR-0030 + ACP wire messages + EscrowVault + replay protection | `[S4-AI-P03]` (this commit) | 2026-11-19 | Code prompt: `strangecoin-net` `protocol/acp.rs` (4 messages `0x0E..=0x11`, secp256k1-signed canonical-JSON envelopes, feature `acp`) + `acp/{handler,nonce}` (escrow verification #24, write-ahead replay #25, `EscrowSettlement` trait with production `NoopEscrowVault` until AI-P04) + shared `strangecoin_core::escrow` calldata codec + `sc.value` host fn (deposit value-binding — pooled-drain guard) + `EscrowVault` WAT example (8 unit tests) + `tests/acp_messages.rs` (8 green: 5 КГ + 3 spec §11 extras) + fuzz target `acp_handler` (nightly matrix #11, stub-harness green) + ADR-0030 Proposed→Accepted with 14 implementation amendments + spec v1.1; found latent `collect_block_codes` off-by-one (mempool 1-based creates miskey the code registry — deploys ride a craft-path workaround in tests, recorded in the commit) |
| AI-P02 | ADR-0029 + MCP server scaffold (7 tools, 4 resources, stdio + HTTP+SSE) | `[S4-AI-P02]` (this commit) | 2026-11-18 | Code prompt: `crates/strangecoin-mcp/` (McpServer JSON-RPC dispatch + Ed25519 signing, 7 tools, 4 resources, stdio + Noise-XX-over-HTTP SSE transports) + root wiring (feature `mcp` default-on, `impl McpBackend for BlockchainFacade`, `--mcp-stdio` + `--mcp-data-dir`, `[mcp]` config, in-process HTTP listener) + `tests/mcp_server.rs` (8 green: 4 КГ + 4 spec extras) + fuzz target `mcp_determinism` (nightly matrix #10) + ADR-0029 Proposed→Accepted with 12 implementation amendments + spec §9/§11/§12; `mcp-cli` round-trip env-gated (`STRANGECOIN_MCP_CLI_TEST=1`, documented setup spec §9.1) |
| AI-P01 | ADR-0028: Strangecoin as cryptocurrency for AI agents (vision + account model) | `[S4-AI-P01]` (this commit) | 2026-11-16 | Design-only: ADR-0028 + `docs/spec/agent_integration.md` (+ 3 sibling specs relocated `analytics/` → `docs/spec/` — path correction, content unchanged); bip32 pin decision fixed (version resolves AI-P05); ADR content originally landed in `689ccbc analytics` (non-conforming message — deviation recorded in commit body) |
| UI-P01 | ADR-0031: Professional UI replacement (render backend + design system principles) | `[S4-UI-P01]` | 2026-11-16 | Design-only: ADR-0031 Status Proposed → Accepted + `docs/spec/ui_professional.md` (уже существовали с `689ccbc`, доведены `a3fead3` — deviation recorded in commit body); pin policy eframe/egui `=0.22.0` + fluent зафиксированы в AGENTS.md §Stage 4 Pin Policy (Cargo.toml не трогается — design-only, прецедент AI-P01); unblocks UI-P02 |
| UI-P02 | Design system + 14 components + tokens + themes + i18n + a11y audit (`crates/strangecoin-ui/`) | `[S4-UI-P02]` (initial `17d1ebe`, completion this commit) | 2026-11-26 | Foundation: `crates/strangecoin-ui/` workspace member, `UiBackend`/`EframeEguiBackend`, 7×11 color shades + 8 spacing + 7 typography + 5 radius + 4 shadow, 14 components × light/dark, 134 locale strings × en/ru/zh. Completion closes the real gaps: deterministic pure-Rust WCAG AA gate (`accessibility.rs` + `focus.rs`: contrast, 2.4.7 focus, 2.5.5 44×44, labels) replacing a no-op curl/node harness; vendored axe 4.9.1 as opt-in `a11y-axe` (advisory); 28 insta style snapshots; 5 per-screen audits; real `[ui] theme/locale` config + manifest-relative fluent resources; strict UI clippy + explicit CI a11y step. Deviations recorded in ADR-0031 Amendment B |

---

## 5. Stage 4 residual obligations (carry-over to Stage 5+)

| Item | Stage | Reason | ADR/SCIP needed |
|------|-------|--------|-----------------|
| Paymaster full impl (`agent_sponsorTx` real) | 5 | Stage 4 ships stub returning "not implemented" | ADR-0032 (Stage 5 paymaster design) |
| Account Abstraction protocol-level | 5 | Stage 4 ships batched tx via WASM contract only (no AA protocol) | SCIP-0002 (AA activation height) |
| EIP-1559 fee market | 5 | Stage 4 uses fixed gas price; `agent_estimateTaskCost` based on fixed | SCIP-0003 (EIP-1559 activation) |
| Mobile UI (iOS/Android) | 5+ | Stage 4 desktop only (retain eframe/egui per ADR-0031) | ADR-0033 (mobile UI strategy — Tauri Mobile vs React Native vs native) |
| Multi-language SDK (Go, Java, C++) | 5+ | Stage 4 — Rust + TS + Python only | (no ADR yet; deferred) |
| Wire ACP-over-gossip (relay через third peer) | 5+ research | Stage 4 — direct peer-to-peer only | ADR-0034 (relayed ACP design) |
| ZK-proofs for ACP escrow | 6+ research | Stage 4 — on-chain txid verification only | ADR-0035 (ZK-ACP) |
| ACP formal spec → TLA+ model | 6+ | Stage 4 — informal spec (`docs/spec/acp_messages.md`) | (TLA+ network spec is Stage 6 ROADMAP item) |
| MCP spec version upgrade (post-2024-11-05) | 5+ | MCP spec churn risk; pin to 2024-11-05 in ADR-0029 | ADR-0029 amendment when MCP spec stabilizes |
| egui accessibility maturity migration | 5+ | If egui adds native screen reader hooks → adopt; else Stage 5+ consider Tauri+Web migration | ADR-0031 amendment or new ADR-0036 |
| Threshold encryption mempool (MEV mitigation) | 5 | ROADMAP Этап 5 | ADR (Stage 5 track) |
| State rent (optional) | 3+/SCIP-gated | ARCHITECT.md §16 open question #5 | SCIP (consensus-changing) |

---

## 6. Cross-stage carry-over (not Stage 4 — listed for visibility)

| Item | Stage | Status | Notes |
|------|-------|--------|-------|
| **SCIP-0001** — replace burned genesis key | 0/mainnet freeze | BLOCKING mainnet | `docs/SCIP/scip-0001-genesis-key-replacement.md`; air-gapped tooling in `examples/`; awaits human ceremony |
| **BUG-S1-013/015** — ops-gates | 0/mainnet freeze | Carry-over | Outside Stage 3/4 scope; tracked in `docs/stage0/CRITICAL_ISSUES_CLOSED.md` |
| Stage 3 residuals: Verkle trie замена SMT | SCIP-gated | Deferred | ADR-0006 amendment; consensus-breaking |
| Stage 3 residuals: State expiry (dormant account removal) | SCIP-gated | Deferred | ADR-0025 marker-only Stage 3; full impl post-Stage 3 via SCIP |
| Stage 3 residuals: Receipts prune / contract storage prune | SCIP-gated | Deferred | Residual Stage 1.5/2 |
| Stage 3 residuals: Block-STM (parallel execution) | 3+/Stage 6 | Deferred | Differential serial-vs-parallel separate track |
| Stage 3 residuals: Wire snapshot sync (GET_SNAPSHOT P2P) | 4+ | Deferred | S3-P13 file-based only Stage 3 |
| Stage 3 residuals: Wire witness integration в gossip/sync | 4+ | Deferred | S3-P11 node API only Stage 3 |
| Stage 3 residuals: Персистентный SMT (trie-узлы в DB) | Residual ADR-0024 | Deferred | invariant #1 rebuild preserved Stage 3 |
| Stage 3 residuals: Erlay full minisketch impl (impl_id=1) | SCIP-gated | Deferred | Carry-over Stage 2 |
| Wallet перенос в отдельный крейт | 4+ | Stage 4 (UI-P02..UI-P05 partial via `crates/strangecoin-ui/`) | ARCHITECT.md §10.5 mentions; full wallet crate Stage 5+ |
| PoS migration (BLS12-381, slashing, validator set) | 7 | PLANNED | ROADMAP Этап 7; ADR-0003 baseline |
| External security audit | 6 | PLANNED | ROADMAP Этап 6 |
| Formal verification of consensus rules | 6 | PLANNED | ROADMAP Этап 6 |

---

## 7. Process

1. **Update cadence:** BACKLOG.md обновляется при каждом коммите `AI-P##` / `UI-P##` (move from §1 to §4 with commit hash).
2. **Review cadence:** weekly review of §3 (Blocked) — unblock what's ready; §5 (Residual) — promote to §1 when target stage opens.
3. **Cross-link:** every PR closing an `AI-P##` / `UI-P##` references this file in commit message (`Updates analytics/BACKLOG.md §1: AI-P02 done → §4`).
4. **No orphan items:** every item must have an ADR (if architectural) or spec (if protocol) or both — never just a line in BACKLOG.
5. **No silent deferral:** if an item moves from §1 to §5 (Residual), commit message must explain why (e.g., "Stage 4 scope too large; deferred to Stage 5 per ADR-0032 paymaster design").

---

*Файл создан 2026-11-04 вместе с расширением `prompt-stage3.md` §8..§14. Поддерживается в актуальном состоянии по мере закрытия промптов.*
