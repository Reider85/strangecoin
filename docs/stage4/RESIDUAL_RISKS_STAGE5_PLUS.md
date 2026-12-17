# Stage 4 Residual Risks for Stage 5+ (S4-VER-P01)

**Document**: `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md`
**Status**: Complete ✅
**Date**: 2026-12-08
**Prompt**: S4-VER-P01 (`analytics/prompt-stage4.md`)

Regression-перечень residual-рисков Stage 4 после закрытия всех промптов
(S4-core-P01..P08, AI-P05..AI-P09, S4-ui-P01..P04, S4-res-P01..P04):
JSON-RPC/WS, HD wallet + SDK/devnet, indexer/GraphQL, explorer/faucet,
MCP hardening, реальный ACP settlement, web SPA + design system, wire
snapshot/witness и ops-пакетирование. Не дублирует
`docs/stage4/INVARIANTS_ENFORCED.md` §Residual и
`docs/stage4/THREAT_MODEL_STAGE4.md` §4 — ссылается. Продолжает
`docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` (carry-over §3/§4 ниже).

## 1. Stage 5+ attack surface (новые риски / отложенные фичи)

| Risk | Описание | Fix path |
|------|----------|----------|
| Paymaster / Account Abstraction (ERC-4337 analog) | `agent_sponsorTx` и AA-методы сейчас — typed `-32601` «Stage 5 paymaster»; no social recovery, no bundler/paymaster verification, key-compromise residual V-23 не закрыт | Stage 5 (SCIP + activation height до mainnet freeze); `docs/spec/agent_integration.md`, `docs/spec/rpc_api.md` typed-error контракт |
| EIP-1559 dynamic base fee / fee market (инвариант #20) | fee=0 → `fee_burned + fee_to_miner` тривиально; `FEE_SC_PER_GAS = 0` в MCP/SDK; fee-market DoS (feespiral) вне scope | Stage 5 (dynamic base fee + burning split, SCIP); constructor gas/fee burning — тот же трек |
| Threshold encryption mempool | Мемпул не скрывает транзакции до включения; MEV-frontrunning/sandwich (V-08/V-10) остаются | Stage 5 (threshold encryption impl); включение в консенсус — SCIP. S5-core-P04: v1 trusted key holder (ADR-0040, SCIP-0005); DKG — Stage 6+ residual (V-61) |
| Batch auctions / inclusion lists | Отложенные механизмы censorship resistance (V-09) и fair ordering | Stage 5+ опционально / Stage 7+ (PoS inclusion lists) |
| Mobile UI (iOS/Android) | Web SPA (explorer/agent console/faucet) адаптивны, но нативного mobile-клиента нет; push-уведомления/offline keystore — вне scope | Stage 5+ (mobile track); дизайн-токены переиспользуются (`assets/design/tokens.toml`) |
| Go / Java / C++ SDK | Есть Rust SDK + TS/Python генерация типов (`ts-rs`, `sdk/typescript/`, `sdk/python/`); нативные SDK других языков отсутствуют | Stage 5+ (language bindings); контракт — `docs/spec/sdk.md` + RPC surface |
| ACP-over-gossip relay | ACP сейчас идёт через Noise-соединения и opt-in `agent_*`/JSON-RPC relay (:9002/:8545); широкий gossip-relay с кворумом не реализован | Stage 5+ (wire track); ответственность за доступность relay — ops (несколько независимых агентов) |
| ZK-ACP | Нет zero-knowledge доказательств корректности ACP-task/escrow вне on-chain receipt; доверие к исполнению — через receipt + lifecycle | Stage 6+ research; SCIP-gated (consensus-adjacent) |
| MCP spec upgrade | Спецификация зафиксирована на `2024-11-05` (`docs/spec/mcp_server.md` §9.1); новые редакции OAuth/tool annotations могут потребовать миграции transport/session | Stage 5+ (ADR-0029 amendment + отдельный трек); не путать с версией протокола Strangecoin |
| WIT / Wasm Component Model для ABI | ABI — JSON-документ + канонический head/tail codec; WITComponent Model не интегрирован | Stage 4+ / Stage 5 (ADR-0012/0013 прецедент, SCIP-gated если станет consensus-relevant) |
| Verkle/KZG вместо SMT, state expiry, receipts/contract-storage prune, state rent | Консенсус-изменения, SCIP-gated carry-over из Stage 3; witness v2 по-прежнему over SMT | Stage 5+ через SCIP + activation height (ADR-0006/0024/0025) |

## 2. Stage 4-specific residuals (dev-experience surface)

| Risk | Описание | Fix path |
|------|----------|----------|
| ACP-lifecycle проекции в indexer не ревертируются на reorg | `acp/lifecycle/` + `bytx/` хранят terminal-состояния, keyed by task; GraphQL/agent console показывают их и после `BlockReorged`, пока не наступит новый таймаут. Это **derived UI**, не consensus state; #30 покрывает block/tx/activity-проекции, но не lifecycle | ADR-0024 Amendment C / ADR-0031 Amendment F, `docs/spec/indexer.md` §11 FBP; явная пометка в UI, eventual reindex — Stage 5+ |
| Индексная БД v1 не мигрируется | `INDEXER_FORMAT_VERSION=2` fail-closed с regenerate-hint; старые индексы удаляются/пересоздаются из цепочки (cost, не correctness) | Config/regenerate runbook в `docs/spec/indexer.md`; миграция формата — Stage 5+ при необходимости |
| JSON-RPC публичный порт | По умолчанию `[rpc] enabled=false` + loopback; оператор, открывающий `:8545` наружу, берёт на себя auth/TLS/файрвол — протокол не обеспечивает auth | V-53; `[rpc]` config + reverse-proxy runbook (ops); auth — Stage 5+ если станет requirement |
| WS flood / event storm | Token bucket + `max_connections` + batch cap ограничивают, но легально дорогие подписки остаются; CSPRNG/clock нет в encoding-путях | V-54; tuning через `[rpc]`; адаптивные лимиты — Stage 5+ |
| MCP write-tool сессии | Fail-closed авторизация есть, но долгоживущие HTTP+SSE сессии требуют операционного контроля (TTL/revocation) | V-55 (V-MCP-01/02); `SessionAuthorizer`, height-based TTL; ревокация — Stage 5+ |
| Faucet draining / hot-wallet ops | UTC-день per-IP+per-address quotas + captcha + balance-floor; распределённый атакующий со множеством addresses/IP — операционный риск; hot-wallet ключи требуют отдельной ротации | V-57; несколько faucet-инстансов + внешний WAF (ops); mainnet fail-closed |
| Web UI axe / CORS / XSS | `color-contrast` отключён в jsdom (нет layout); фокус-ловушки и клавиатурные последовательности — ручной PR checklist; CORS — через `[explorer] allowed_origins` | V-59; `gen_tokens.py --check` (контраст) + ручная проверка; e2e axe в реальном браузере — Stage 5+ |
| npm / web supply-chain | CI-authoritative `npm audit --audit-level=high`; на хосте нет `gh` CLI, результат CI-прогона неверифицируем; Pages deploy — CI-only | V-60; точные пины + lockfiles (ADR-0036); Dependabot + CI-прогоны — продолжить в Stage 5+ |
| Ops-пакетирование (Docker/systemd/release) | `docker compose config` / `systemd-analyze verify` / release-ассеты — CI/ops-only, на dev-хосте не верифицируются; v3 release-run (#14) был red на `Sign artifacts` | S4-res-P04 / S4-VER-P02; preflight-guard + sign retry в `release.yml`; полный v4 release — только после DoD |

## 3. Carry-over SCIP-gated (consensus-changing, отложено)

| Risk | Stage | Комментарий |
|------|-------|-------------|
| Verkle/KZG замена SMT | Stage 5+ (SCIP; ADR-0006) | Witness v2 остаётся over SMT, 256-братские proof'ы; замена — consensus-breaking |
| State expiry (dormant accounts) | Stage 5+ (SCIP; ADR-0025) | Stage 3 — только touch-tracking маркеры; revival semantics для witness не реализованы |
| Receipts prune / contract storage prune | Stage 5+ (SCIP) | Receipts — derived; контракты с storage не удаляются |
| State rent / global state cap | Stage 5+ (SCIP) | Per-contract 1MB cap не закрывает спам множеством контрактов |
| Fee market / constructor gas burning (#20) | Stage 5 (SCIP) | fee=0; AA/paymaster typed `-32601`; смена fee-правил = activation height |
| Erlay minisketch full impl (impl_id=1) | SCIP-gated (carry-over Stage 2) | Active impl — documented stub (`impl_id=0`), ADR-0021 escape hatch |
| Peer scoring weights / seed rotation / TOFU pinning | Stage 4+/6 (ops + возможный SCIP) | Веса и пороги — config, не consensus; автоматическая ротация seed'ов — Stage 6+ (V-16 residual) |

## 4. Carry-over non-SCIP (Stage 5+ / mainnet track)

| Risk | Stage | Комментарий |
|------|-------|-------------|
| Block-STM parallel execution | Stage 3+ (anti-goal Stages 1.5–4) | Serial execution; требуется deterministic parallelism + differential serial-vs-parallel |
| TLA+ формальная верификация network protocol | Stage 6 | `docs/spec/consensus.tla` — только консенсус (35,207 состояний PASS, 10 инвариантов); Noise/gossip/Erlay/ACP не формализованы |
| External security audit | Stage 6 | Security audit track (carry-over Stage 1.5/2/3) |
| K-framework / ZK-VM | Stage 6+ research | Формальная верификация WASM subset; ZK-ACP/ZK-VM — research |
| wasmi interpreter 0-days | continuous | Fuzz + differential wasmi vs wasmtime (15 nightly target'ов), portable-dispatch в fuzz-сборке |
| Контракт-level бизнес-логика (rug-pull, ABI misuse) | Stage 5+ (SDK, audits) | Sandbox не защищает от «легитимно злонамеренного» кода; ACP escrow — только один контракт |
| Persistent SMT (trie-узлы в DB) | Stage 5+ (ADR-0024 residual) | State root recompute in-memory; rebuild-from-chain (#1) остаётся авторитетом |
| Deep-history witness build | Stage 5+ | `[sync] witness_cache_capacity` снимает повторный replay, но cold-miss остаётся O(height) |
| Snapshot withholding / mirror availability | Stage 5+ ops | Wire fallback на full replay честный; несколько независимых snapshot-пиров — ответственность оператора |
| SCIP-0001 (genesis key replacement) + ops-gates BUG-S1-013 (PGP-key offline keygen) / BUG-S1-015 (offline genesis key air-gapped keygen) | mainnet freeze | Human ops; НЕ блокируют Stage 4 (regtest/devnet scope); carry-over Stage 1.5/2/3 |

## 5. Anti-goals Stage 5+ (cross-ref)

Полный anti-goal список — `analytics/prompt-stage4.md` §5 + AGENTS.md
§Key Constraints. Не дублируется; ключевые: PoS migration (Stage 7),
validator set rotation/slashing/staking (Stage 7), BLS12-381 +
`bls_aggregate` (Stage 7), multidimensional fees/PBS (Stage 6+ research),
K-framework/ZK-VM (Stage 6+), external audit (Stage 6).

---

**Related**: `docs/stage4/INVARIANTS_ENFORCED.md` · `docs/stage4/THREAT_MODEL_STAGE4.md` · `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` · `docs/security/THREAT_MODEL.md` v4.0 §7.1e · `analytics/prompt-stage4.md` S4-VER-P01 · ADR-0024/0026/0028/0029/0030/0036
