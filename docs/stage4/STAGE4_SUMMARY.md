# Stage 4 DoD Verification (S4-VER-P02)

**Document**: `docs/stage4/STAGE4_SUMMARY.md`
**Status**: Complete ✅ (annotated tag `v4.0.0-stage4`; release assets — honest FBP, §6)
**Date**: 2026-12-09
**Prompt**: S4-VER-P02 — DoD verification for Stage 4 (Dev-experience + AI agents)
**Prompt refs**: S4-core-P01..P08, AI-P01..AI-P09, UI-P01..UI-P05, S4-ui-P01..P04, S4-res-P01..P04, S4-VER-P01..P02 (`analytics/prompt-stage4.md`)
**Gate**: Tag `v4.0.0-stage4` — Gate Stage 5+
**Predecessor**: Tag `v3.0.0-stage3` (origin peeled `23f4641`, `docs/stage3/TAG_RESOLUTION.md`)

---

## 1. DoD Criteria — 20 items (`analytics/prompt-stage4.md` §4)

Нумерация 1:1 с таблицей покрытия DoD Этапа 4 (ROADMAP «Этап 4» + BACKLOG §2/§5). Коммиты — из `analytics/BACKLOG.md` §4 и `git log`.

| # | Criterion | Evidence | Status |
|---|-----------|----------|--------|
| 1 | `crates/strangecoin-api/` JSON-RPC (`eth_*`, `sc_*`, WS, CLI) | S4-core-P01 `d7eac8a`: `crates/strangecoin-api/src/{server,eth,sc,ws}.rs`, `ChainBackend` for `BlockchainFacade`, opt-in `[rpc]` + `--headless`, `tests/rpc_{eth_read,send_raw,subscribe,rate_limit}.rs` (17 green), `docs/spec/rpc_api.md`. CLI wallet — S4-core-P02 `762ccec` | ✅ |
| 2 | HD Wallet BIP-39/44 + SLIP-44 + Ledger | S4-core-P02 `762ccec`: `crates/strangecoin-wallet/` (pinned `bip39 =2.2.2`, `bip32 =0.5.3`, vendored ru wordlist), `docs/SLIP44-registration.md` (draft), `tests/cli_wallet.rs`, Ledger behind default-off feature (hardware not locally verified — FBP). S4-res-P04 `af876d9` completes the extraction | ✅ (FBP: hardware) |
| 3 | SDK `cargo-strangecoin` | S4-core-P03 `8dd95bb`: `crates/strangecoin-sdk/`, `crates/strangecoin-cli/`, `templates/contract/`, `docs/spec/sdk.md`; `cargo strangecoin new/test/deploy/verify/fuzz`, `tests/sdk_e2e.rs`; honest exit 3 without cargo-fuzz (FBP) | ✅ |
| 4 | Local devnet (prefund/mine/fork) | S4-core-P04 `d626403`: `src/cli/devnet.rs`, `src/devnet_core.rs`, `src/bin/sc.rs`, `tests/devnet_e2e.rs` (4 green), `docs/spec/devnet.md`; `timestamp = height × 1s`, regtest-only fork. No `--automine` (FBP §7) | ✅ |
| 5 | Block explorer (web) | backend S4-core-P05 `083584b` (`crates/strangecoin-api/src/explorer/`, `docs/spec/explorer_api.yaml`, 4+2 tests); SPA S4-ui-P01 `0b882de` (`tools/explorer/web/`, 21 vitest, axe 0 critical, `docs/spec/ui_web.md`) | ✅ |
| 6 | Testnet faucet (rate limit, captcha) | S4-core-P06 `e1431ac` (`src/faucet/`, `tests/faucet.rs`, mainnet fail-closed, UTC-day quotas); web S4-ui-P03 `2752056` (`tools/faucet/web/`, 16 vitest, axe 0 critical, `docs/spec/faucet_web.md`). Live captcha provider not locally verified (FBP) | ✅ |
| 7 | Indexer (GraphQL, events, agent activity) | S4-core-P07 `bb1cbc2`: `crates/strangecoin-indexer/` (async-graphql `=7.0.17`), `src/indexer_bridge.rs`, `tests/indexer.rs` (reorg Phase A/B, 2-agent ACP, batches), `docs/spec/indexer.md`; `INDEXER_FORMAT_VERSION=2` fail-closed | ✅ |
| 8 | Metrics (Prometheus, OpenTelemetry) | S4-core-P08 `8678ecd`: `src/metrics/`, `src/metrics_otel.rs`, `tests/metrics.rs`, `tools/metrics/dashboard.json`, `docs/spec/metrics.md`; honest `*_available=0` markers, opt-in OTel bridge | ✅ |
| 9 | MCP server (tools/resources/transports/determinism/signature) | AI-P02 `51b8eb5` + AI-P07 `e9ce055`: `crates/strangecoin-mcp/` (7 tools, 4 resources, stdio + Noise-XX HTTP/SSE, signed envelope), `tests/mcp_server.rs` (8+4), `crates/strangecoin-mcp/tests/determinism.rs` (11 arms), `fuzz/fuzz_targets/mcp_determinism.rs`; `docs/ADR/0029-*.md`, `docs/spec/mcp_server.md` v1.2. mcp-cli round-trip env-gated (FBP) | ✅ |
| 10 | ACP transport (wire, escrow #24, replay #25, rate limit) | AI-P03 `23f4641` + AI-P08 `79e1168`: `crates/strangecoin-net/src/{protocol/acp.rs,acp/}`, `src/acp/settlement.rs`, `src/storage/acp_lifecycle.rs`, `tests/{acp_messages,acp_settlement}.rs`, `RealEscrowVault` receipt-checked, height-driven timeout refund; ADR-0030 Amendment A | ✅ |
| 11 | Agent JSON-RPC surface (live, без hardcoded) | AI-P04 `a7a6c34`/`578d1e4` + AI-P06 `2423ffa`: 14 live `agent_*` methods, `src/storage/agent_session.rs` height-TTL, `src/blockchain/agent_backend.rs`, `tests/agent_rpc.rs`; fixture branches deleted, `agent_getActivity` from indexer with typed `-32017` | ✅ |
| 12 | Agent SDK (Rust/TS/Python) + agent devnet + 3-agent e2e | AI-P05 `36de083`: `crates/strangecoin-sdk/src/{agent,acp_client,mcp_client}.rs`, `sdk/typescript/`, `sdk/python/`, `examples/agent_cookbook/`, `tests/agents_three_party.rs` (3 agents, 2 on-chain escrows). TS/npm tests CI-only (FBP) | ✅ |
| 13 | ACP/MCP bindings + cookbook | AI-P09 `6e59596`: `sdk/catalog/catalog.json` + generated Rust/TS/Python catalog, `agent_acpSend` relay (`:9002` + `:8545`), `tests/{agent_acp_relay,mcp_catalog_sync}.rs`, `docs/agents/cookbook.md`, ADR-0029 Amendment 14 | ✅ |
| 14 | Professional UI (egui design system, screens, a11y, i18n, strangler) | UI-P01..P05 (`71a89c9`, `17d1ebe`/`9456e59`, `db7c770`, `0399459`, `451e080`) + S4-ui-P04 `43311e0`: `crates/strangecoin-ui/`, `assets/design/tokens.toml`, 5 screens, 28 insta snapshots, `tests/{screens_a11y,token_codegen,token_contrast}.rs`; ADR-0031 Amendments A–G. Keyboard focus trap — manual checklist (FBP) | ✅ |
| 15 | Modern web UI (explorer/console/faucet/docs) | S4-ui-P01/P02/P03 (`0b882de`, `03ea87c`, `2752056`): three SolidJS SPAs + shared `tools/web-kit/`, `tools/agent-console/`, `docs-site/` (16 deterministic chapters), one Pages deploy (`.github/workflows/pages.yml`), e2e `tests/{agent_console_e2e,faucet_explorer_e2e,docs_quickstart_smoke}.rs`; vitest 21/27/16, axe 0 critical. Pages/npm CI-authoritative (FBP) | ✅ |
| 16 | IDE support (partial) | S4-core-P03 `8dd95bb`: self-contained `templates/contract/` + `cargo strangecoin test` clippy rules. Full rust-analyzer/IDE track is an explicit anti-goal (`analytics/prompt-stage4.md:860,886`) | ✅ (FBP: partial) |
| 17 | Fuzzing harness | 15 targets in `fuzz/fuzz_targets/` (incl. `jsonrpc_decode`, `state_witness_decode`, `mcp_determinism`, 3 ACP targets), `.github/workflows/nightly.yml`; local fallback soak 397,553 inputs / 0 panics (`docs/stage4/INVARIANTS_ENFORCED.md:141`). Coverage-guided runs CI-only (FBP) | ✅ |
| 18 | Wire snapshot / witness / witness v2 | S4-res-P01 `9f09c24`, P02 `fa44be7`, P03 `592d886`: net tags `0x12..=0x18`, capabilities `Snapshot/Witness/WitnessV2`, `WITNESS_FORMAT_VERSION=2` + stateless VM verify; `tests/{snapshot_wire,stateless_light_client,stateless_vm_differential}.rs`; ADR-0026 B / ADR-0024 D,E | ✅ |
| 19 | Wallet crate / legacy-migrate removal / Docker+systemd ops | S4-res-P04 `af876d9` (+ `8a8eaeb` CI): `crates/strangecoin-wallet/`, removal of `rusty-leveldb` (runtime + dev), `Dockerfile`, `docker-compose.yml`, `strangecoin.service`, `docs/ops/`, CI `ops-artifacts`; `cargo tree -i rusty-leveldb` empty, 9 targeted tests. Compose/systemd live smoke — CI/ops-only (FBP) | ✅ |
| 20 | Invariants + threat model + DoD + tag | S4-VER-P01 `431fb98`: 30/30 (`docs/stage4/INVARIANTS_ENFORCED.md`), `THREAT_MODEL_STAGE4.md` V-53..V-60, `docs/security/THREAT_MODEL.md` v4.0, `RESIDUAL_RISKS_STAGE5_PLUS.md`; this document + annotated tag `v4.0.0-stage4` | ✅ |

**Итог: 20/20 ✅** (9 строк с явно задокументированными FBP — CI-only/hardware/partial; ни один не «не проверено без причины»).

---

## 2. What was delivered (23 промпта + верификация)

| Prompt | Commit | Date | Summary |
|--------|--------|------|---------|
| S4-AI-P01 | `a3fead3` | 2026-11-16 | ADR-0028 + `docs/spec/agent_integration.md` (vision + account model) |
| S4-AI-P02 | `51b8eb5` | 2026-11-18 | ADR-0029 + `crates/strangecoin-mcp/` (7 tools, 4 resources, stdio + HTTP/SSE) |
| S4-AI-P03 | `23f4641` | 2026-11-19 | ADR-0030 + ACP wire `0x0E..=0x11`, escrow #24, replay #25, WAT EscrowVault |
| S4-AI-P04 | `a7a6c34` + `578d1e4` | 2026-11-24 | 12 `agent_*` JSON-RPC методов, session/challenge, batch codec |
| S4-UI-P01 | `71a89c9` | 2026-11-16 | ADR-0031 + `docs/spec/ui_professional.md` |
| S4-UI-P02 | `17d1ebe` + `9456e59` | 2026-11-26 | design system, 14 компонентов, a11y gate, i18n/config |
| S4-UI-P03 | `db7c770` | 2026-11-26 | wallet screen + `WalletBackend` + strangler launcher |
| S4-UI-P04 | `0399459` | 2026-11-26 | dashboard + tx detail (receipts/witness) |
| S4-UI-P05 | `451e080` | 2026-11-27 | agent activity + settings + a11y closeout + Changelog 4.0.0 (Unreleased) |
| AI-P05 | `36de083` + `ff774d1` | 2026-12-04 | SDK Rust/TS/Python + agent devnet + 3-agent e2e |
| AI-P06 | `2423ffa` + `4d2cd27` | 2026-12-04 | live `agent_*` (14), height-TTL sessions, indexer-backed activity |
| AI-P07 | `e9ce055` | 2026-12-05 | MCP hardening (pagination, caps, EventBus, session auth, determinism) |
| AI-P08 | `79e1168` + `32100d4` | 2026-12-05 | `RealEscrowVault`, lifecycle state machine, height timeout refund |
| AI-P09 | `6e59596` | 2026-12-05 | ACP/MCP bindings + cookbook + `agent_acpSend` relay |
| S4-core-P01 | `d7eac8a` | 2026-12-01 | JSON-RPC 2.0 (`eth_*`/`sc_*`, HTTP+WS) + node wiring |
| S4-core-P02 | `762ccec` | 2026-12-01 | HD wallet BIP-39/44, SLIP-44 draft, CLI, Ledger feature |
| S4-core-P03 | `8dd95bb` | 2026-12-01 | `cargo-strangecoin` SDK/CLI + contract template |
| S4-core-P04 | `d626403` | 2026-12-02 | local devnet `start/mine/fork`, instant mining |
| S4-core-P05 | `083584b` | 2026-12-02 | explorer REST backend + O(1) search + OpenAPI |
| S4-core-P06 | `e1431ac` | 2026-12-02 | testnet faucet service + quotas + captcha seam |
| S4-core-P07 | `bb1cbc2` | 2026-12-03 | indexer + GraphQL + agent activity (ADR-0024 B) |
| S4-core-P08 | `8678ecd` | 2026-12-03 | Prometheus `/metrics` + opt-in OTel bridge |
| S4-ui-P01 | `0b882de` | 2026-12-06 | explorer SPA + ADR-0036 + a11y CI |
| S4-ui-P02 | `03ea87c` | 2026-12-07 | agent console SPA + shared web kit + `INDEXER_FORMAT_VERSION=2` |
| S4-ui-P03 | `2752056` | 2026-12-07 | faucet SPA + mdBook docs-site + one Pages deploy |
| S4-ui-P04 | `43311e0` | 2026-12-07 | design system 2.0 (single tokens/i18n source), AA gate |
| S4-res-P01 | `9f09c24` | 2026-12-07 | wire snapshot sync (commitment-first, capability-gated) |
| S4-res-P02 | `fa44be7` | 2026-12-08 | wire witness relay + decoder fuzz + light-client e2e |
| S4-res-P03 | `592d886` | 2026-12-08 | witness v2 + stateless VM verify (storage-sibling proofs) |
| S4-res-P04 | `af876d9` + `8a8eaeb` | 2026-12-08 | wallet crate extraction, LevelDB window closed, Docker/systemd |
| S4-VER-P01 | `431fb98` | 2026-12-08 | 30/30 invariants, threat model v4.0, Stage 5+ residuals |
| S4-VER-P02 | (this commit) | 2026-12-09 | DoD 20/20, honesty audit, Changelog 4.0.0, versions, tag `v4.0.0-stage4` |

**Parallelism/gates**: ADR → code (`prompt-stage4.md` §3 #2); core П01/П02 ∥ residual ∥ AI-extension; web-трек — после соответствующих core-бэкендов; verification — строго последним (#5); тег — только после 100% DoD (#6). Гейт #2 («ADR до кода») исполнен в режиме **same-commit ADR+code** в пяти случаях: ADR-0036 — `0b882de`, ADR-0026 Amendment B — `9f09c24`, ADR-0024 Amendment D — `fa44be7`, Amendment E — `592d886`, ADR-0030 Amendment A — `79e1168`; семантическая полнота аменд подтверждена ретро-ревью (`analytics/retro-stage4.md`), но буквальный отдельный коммит аменды ДО кода отсутствует (FBP §5 #9). ADR-0036 Amendment C (`eac2cc8`) — корректный отдельный коммит до кода BF-S4-P06 (`e15814c`). Оговорка гейта #4: production-settlement AI-P08 был закрыт до AI-P05 по операторскому решению, FBP в `docs/ADR/0028-*.md` B/A. Урок для Stage 5: аменда — отдельным коммитом до первого кодового (`git log --follow docs/ADR/<file>.md`).

---

## 3. Verification runs

### 3.1 S4-VER-P01 (2026-12-08, `431fb98`) — переиспользовано как regression baseline

| Run | Command | Result |
|-----|---------|--------|
| Compilation / lint | `cargo clippy --all-targets -- -D warnings` | **green**, exit 0, 0 warnings (`target/s4ver_clippy.log`) |
| Workspace suite | `cargo test --workspace -j 2` | **green** — **160 suites / 1453 passed / 0 failed** (`target/s4ver_workspace.log`). Baseline Stage 3 — 101 suites / 912 passed; дельта Stage 4: +59 suites / +541 passed |
| Fuzz fallback | `cargo run --example canonical_decode_soak` | **green** — 397,553 inputs / 0 panics за 10 s (`target/s4ver_fuzz_smoke.log`). Coverage-guided 15 nightly targets — CI-only (нет libFuzzer/ASan на windows-gnu) |
| Web | vitest + axe (portable Node 22.23.5) | explorer **21/21** + axe 6/6, console **27/27** + axe 5/5, faucet **16/16** + axe 2/2 — 0 critical. CI jobs `web-ui`/`agent-console-web`/`faucet-web` остаются авторитетными |
| Invariants | 26 baseline + #27–#30 | **30/30 enforced**, 0 regressions (`docs/stage4/INVARIANTS_ENFORCED.md:137-143`) |

### 3.2 S4-VER-P02 (2026-12-09, этот коммит)

| Run | Command | Result |
|-----|---------|--------|
| Preflight | `powershell -File scripts\dev\check-disk.ps1` | C: free **116.7 GB** (> abort 40 GB, > warn 100 GB); `target/` 458.2 GB > budget 150 GB — предупреждение скрипта, prune не выполнялся (сознательно: полный cold-cycle после `cargo clean` ≈30 мин) |
| Version consistency | `cargo check --workspace` | **green**, exit 0, 12 crates `"4.0.0" / "0.3.0" / "0.2.0" / "0.1.0"`, `Finished dev in 2m 37s` (`target/s4ver_p02_check.log`); `Cargo.lock` обновлён |
| Lint | `cargo clippy --all-targets -- -D warnings` | **green**, `CLIPPY_EXIT=0`, 0 warnings, `Finished in 3m 31s` (`target/s4ver_p02_clippy.log`) |
| Workspace suite | `cargo test --workspace -j 2` (detached, лог в `target/s4ver_p02_test.log`) | ⚠️ **прерван + причина (FBP)**: Windows GNU линковка ~45 test-exe при `-j 2` шла >1.5 ч (~15 мин на пару bin'ов, `ld` с ~100 s CPU на каждый), не дойдя до запуска тестов; процесс остановлен, `target/s4ver_p02_test.exit = ABORTED_LINK_BUDGET`. Authoritative — зелёный прогон S4-VER-P01 (§3.1) на том же коде |
| Honesty grep-gates | см. §4 | **green** — 0 production fixture/hardcoded данных; все совпадения — комментарии, `#[cfg(test)]` и явные mock-бэкенды (`target/s4ver_p02_grep*.log`) |

Код в этом коммите не меняется — только версии, Changelog, docs и мета-файлы; поэтому счётчики S4-VER-P01 остаются authoritative для Stage 4, а зелёный `cargo check --workspace` подтверждает, что бамп версий не разорвал сборку. Полный повторный test-run — CI-authoritative (прецедент S4-ui-P04/S3-P08, §Common Gotchas AGENTS.md).

---

## 4. Honesty audit (КГ S4-VER-P02)

| Gate | Проверка | Результат |
|------|----------|-----------|
| 0 hardcoded fixture-данных в production RPC/UI | source-scan `src/{api,blockchain,lib}.rs`, `crates/strangecoin-api/src/`, `crates/strangecoin-ui/src/`, `src/{faucet,metrics}/`, `tools/{explorer/web,agent-console,faucet/web}/src/` на `hardcoded\|fixture\|fake\|TODO\|todo!\|unimplemented!` (`target/s4ver_p02_grep_hardcoded_{rs,web}.log`). Все совпадения — комментарии об отсутствии fixture, `#[cfg(test)]` (`src/metrics/mod.rs:455-456`) или явные mock-бэкенды (`crates/strangecoin-ui/src/backend.rs:398,498`) | ✅ green — 0 production fixture |
| Stub-методы — typed errors со ссылкой на Stage 5+ | `agent_sponsorTx` → `-32601` (`crates/strangecoin-api/src/error.rs:77-80,122-123`, `docs/spec/agent_integration.md:203-238`), `sc_getWitness` → честно v1 (`BACKLOG.md:54`), tip-only receipts/logs → `-32044`, faucet mainnet → fail-closed, `*_available=false`/`receipts_available=false` вместо фабрикации (`target/s4ver_p02_grep_stubs.log`) | ✅ green |
| Бейджи/версии соответствуют фактам | `README.md:12-17`, `analytics/README.md:11-20` (CI/release/license/testnet-only/AI-agent ready); `README.md:23` обновлён с 1,355+ на **1,453 passing tests (160 suites)**, что совпадает с S4-VER-P01; 11 crates — фактические 11 workspace-крейтов (+ root = 12 members); `analytics/README.md:257-262` — Stage 4 DONE | ✅ green |
| Changelog/версии/tag согласованы | root/core `4.0.0`, existing crates по семантике, первые релизы `0.1.0`; `Changelog.md` §4.0.0; annotated `v4.0.0-stage4` | ✅ |

---

## 5. Deviations / FBP (сводка)

1. **IDE-трек частичный** — `templates/contract/` + clippy-правила вместо rust-analyzer plugin (anti-goal `analytics/prompt-stage4.md:886`); ROADMAP-строка не блокирует тег.
2. **CI-only проверки** — coverage-guided fuzz (15 target'ов), npm `ci/audit`, axe в hosted CI, Pages deploy, Docker compose smoke, `systemd-analyze verify`, cosign/SLSA release pipeline: на хосте нет libFuzzer/ASan, `gh`, Docker daemon, systemd, signing identity — все помечены «не верифицировано локально + причина», не «проверено» (FBP08/FBP10/FBP11).
3. **CI-only npm-тесты** TS/Python SDK — portable Node 22.23.5 использован локально для vitest/axe, но `npm ci`/audit остаются CI-authoritative.
4. **Hardware Ledger** — mock APDU-транспорт в CI; реальное железо не проверено.
5. **Release-ассеты v4** — полный набор (6 бинарей + SHA256SUMS.txt + cosign + SLSA) не проверен локально; dry-run сценарий и preflight/sign-retry подготовлены (`docs/ops/release.md`, `.github/workflows/release.yml`); подробности — §6.
6. **Свежий `cargo test --workspace` не завершён локально** — Windows GNU link-бюджет (~45 test-exe, >1.5 ч на линковку, см. §3.2); код не менялся с S4-VER-P01, где тот же прогон зелёный (160 suites / 1453 passed). `cargo check --workspace` в этом коммите зелёный; CI остаётся authoritative. Прецедент — S4-ui-P04 / S3-P08 (FBP).
7. **Версия indexer `0.2.0`** — операторское решение «полный бамп существующих крейтов» (вместо буквального «первые релизы 0.1.0 для strangecoin-indexer» из `analytics/prompt-stage4.md:810`). Consensus/data-layout не затрагивает (отдельная БД индекса, `INDEXER_FORMAT_VERSION=2` не меняется); зафиксировано здесь как FBP.
8. **Операторские отклонения предыдущих промптов** (отдельный listener `:9002`, `agent_acpSend` на обоих listener'ах, lifecycle-проекции не ревертируются на reorg, witness v1 в `sc_getWitness`, etc.) — все зафиксированы в spec §FBP и ADR-амендах, сюда не дублируются.
9. **ADR-before-code executed as same-commit (BF-S4-P09)** — гейт §3 #2 для ADR-0036 / ADR-0026 Am.B / ADR-0024 Am.D+E / ADR-0030 Am.A исполнен в том же атомарном коммите, что и код (`0b882de`, `9f09c24`, `fa44be7`, `592d886`, `79e1168`); BACKLOG и тексты аменд при этом заявляли «перед кодом». Дефект процессный (содержание аменд полно и соответствует реализации), не функциональный — консенсус, wire-семантика и тесты не пересмотрены. Доки приведены к факту в BF-S4-P09; урок и проверка `git log --follow` перенесены в `analytics/retro-stage4.md` и чек-лист верификации Stage 5 (`analytics/BACKLOG.md` §5). ADR-0036 Am.C (`eac2cc8`) — корректный прецедент отдельного коммита.

---

## 6. Release / tag (урок BF-S3-P05)

**Версии (Cargo.toml == Changelog 4.0.0 == tag `v4.0.0-stage4`)**:

| Package | Version | Basis |
|---------|---------|-------|
| `strangecoin` (root), `strangecoin-core` | `4.0.0` | major Stage 4 (root/core) |
| `strangecoin-vm-wasm` | `0.3.0` | existing crate: `sc.value` host fn + VM witness path |
| `strangecoin-net`, `strangecoin-storage`, `strangecoin-mcp`, `strangecoin-ui`, `strangecoin-api`, `strangecoin-indexer` | `0.2.0` | existing crates: wire/capability/schema/API-expansion (indexer — operator FBP, §5 #6) |
| `strangecoin-wallet`, `strangecoin-sdk`, `strangecoin-cli` | `0.1.0` | first release |

Path-dep requirements synced: `Cargo.toml:18,25,28,31,35`, `crates/strangecoin-net/Cargo.toml:10`, `crates/strangecoin-mcp/Cargo.toml:11,16`.

- **Тег**: annotated `v4.0.0-stage4`, создаётся в том же коммите, что и этот документ (FBP10, прецедент S3-P15/S2-P24); иммутабелен — hotfix только новым тегом `v4.0.x`.
- **Preflight-guard**: `.github/workflows/release.yml` `preflight` сверяет peeled-SHA тега на origin с целевым коммитом; `workflow_dispatch → allow_retag=true` — единственное осознанное исключение; `dry_run` (default false) — build + sign без публикации (`docs/ops/release.md`).
- **Sign retry**: `sign` job делает одну bounded retry (5 s) при отказе cosign без `continue-on-error`; v3 run #14 (`44571036571`) упал на `Sign artifacts`, поэтому успех v4-подписей **не предполагается автоматически**.
- **Ассеты**: 6 platform cells (linux x86_64/aarch64, macOS x86_64/aarch64, windows x86_64/aarch64) + `SHA256SUMS.txt` + `*.cosign` / `*.cosign.pem` + SLSA provenance. **Не верифицировано локально**: нет `gh` CLI, Docker daemon и signing identity; run-id — нет (dispatch не выполнялся). Статус «verified» не присваивается до зелёного hosted-run; это явный FBP, а не пропуск.
- **Gate Stage 5+**: открыт тегом; дальше — fee market, AA/paymaster, threshold encryption мемпула (Stage 5), Block-STM/TLA+ network (Stage 6), SCIP-0001 + BUG-S1-013/015 (mainnet freeze).
