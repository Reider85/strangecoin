# prompt-stage5.md — Промпты Stage 5: Экономика (tail emission, EIP-1559, MEV, AA) + agent-economy (MCP, A2A/ACP, UI)

**Документ**: `analytics/prompt-stage5.md`
**Status**: Draft — готов к выполнению (выполнять строго по порядку гейтов §3)
**Date**: 2026-12-13
**Precondition**: тег `v4.0.0-stage4` (S4-VER-P02, annotated; release-ассеты dispatch не верифицирован локально — честный FBP в `docs/stage4/STAGE4_SUMMARY.md`, BACKLOG §4)
**Источники**: `analytics/ROADMAP.md` (Этап 5 — Экономика; §«Критические развилки» Stage 5), `analytics/BACKLOG.md` (§1: «Следующий этап — Stage 5 (fee market/AA/paymaster)»; §5 residual obligations; §6 carry-over), `analytics/ARCHITECT.md` (§3.5 mempool, §3.13 economics, §5 инвариант #20, §7 экономическая модель, §8 SCIP/governance, §15 anti-goals, §17 чек-лист, §19 AI Agent orientation), `docs/ADR/0028..0031`, `docs/ADR/0036`, `docs/stage4/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE4,RESIDUAL_RISKS_STAGE5_PLUS,STAGE4_SUMMARY}.md`, `analytics/prompt-stage4.md` (формат-прецедент), `analytics/retro-stage4.md` §5 (BF-S4-P09 — amendment-first).

---

## Вводное замечание — что уже сделано (не дублировать!)

Stage 4 закрыт полностью (S4-VER-P01/P02, тег `v4.0.0-stage4`, DoD 20/20): JSON-RPC `eth_*`/`sc_*` + 15 живых `agent_*`, HD wallet, SDK (Rust/TS/Python), devnet, explorer (backend + web SPA), faucet (+web), indexer (GraphQL), metrics, MCP (7 tools + hardening AI-P07 + catalog codegen AI-P09), ACP (wire + real EscrowVault settlement + персистентная lifecycle AI-P08 + relay через свой узел AI-P09), agent console, docs-site, design tokens 2.0 (S4-ui-P04), wallet-крейт, Docker/systemd. Ничего из этого НЕ переделывать.

Stage 5 добирает **экономический слой** (ROADMAP Этап 5) + **agent-economy** (BACKLOG §5 — MCP/A2A/UI carry-over). Источники задач:

| Обязанность (BACKLOG §5 / ROADMAP Этап 5) | Закрывающий промпт |
|---|---|
| EIP-1559 fee market (SCIP-0003 reserved) | S5-core-P03 |
| Account Abstraction protocol-level (SCIP-0006 reserved) | S5-core-P05 |
| Paymaster full impl (`agent_sponsorTx` real, ADR-0032 reserved) | S5-core-P06 |
| Tail emission activation (ROADMAP Этап 5, SCIP) | S5-core-P02 |
| Threshold encryption mempool (MEV mitigation, ROADMAP Этап 5) | S5-core-P04 |
| SCIP process: on-chain signaling + activation (ROADMAP Этап 5) | S5-core-P01 |
| Staking infrastructure placeholder (Stage 7 prep, ROADMAP Этап 5) | S5-core-P07 |
| MCP spec upgrade (post-2024-11-05, ADR-0029 amend) | S5-mcp-P02 |
| Wire ACP-over-gossip relay (ADR-0034 reserved) | S5-acp-P01 |
| Multi-node P2P agent devnet (ADR-0028 Amendment F) | S5-acp-P02 |
| egui a11y maturity + mobile UI strategy (ADR-0033 / ADR-0031 amend) | S5-ui-P03 |
| Amendment-first gate (BF-S4-P09 процессный долг) | гейт §3 #2 + S5-VER-P01 |

**Нумерация промптов:** core-трек `S5-core-P01..P07`, MCP-трек `S5-mcp-P01..P02`, A2A/ACP-трек `S5-acp-P01..P02`, UI-трек `S5-ui-P01..P03`, верификация `S5-VER-P01..P02`. Тег `v5.0.0-stage5` НЕ ставится до закрытия всех треков (FBP10-прецедент).

**Нумерация ADR/SCIP (renumbering-прецедент Stage 2/3):** плановые ADR-0027..0032 из ROADMAP «Этап 5» коллизируют с занятыми номерами (0028..0031 — AI/UI, 0036 — web stack). Stage 5 использует: зарезервированные BACKLOG §5 слоты — **ADR-0032** (paymaster), **ADR-0033** (mobile UI), **ADR-0034** (relayed ACP); новые — **ADR-0037..0042** (SCIP signaling, tail activation, EIP-1559, threshold mempool, AA, staking skeleton). SCIP: существует SCIP-0001 (genesis key) и занятый слот SCIP-0002 (state_root enforcement); новые — **SCIP-0003** (EIP-1559 activation), **SCIP-0004** (tail emission activation), **SCIP-0005** (threshold mempool), **SCIP-0006** (AA activation — перенос из 0002 зафиксирован как FBP в ADR-0037).

**Терминология:** A2A (agent-to-agent) = ACP (Agent Communication Protocol, ADR-0030) — в промптах используется проектное имя ACP.

---

## 0. Общий контекст (вставлять в начало каждого промпта)

```
Проект: Strangecoin, Rust, edition 2021, версия 4.0.0 (тег v4.0.0-stage4).
Структура (после Stage 4):
  Монолит (оркестратор): src/main.rs + src/{lib,consensus,economics,mempool,
    network,blockchain,storage,config,cli,address,error,events,api,gui}.rs +
    blockchain/{block_executor,chain_selector,state_cache,blockchain_facade,
    consensus_manager,read_only}.rs + cli/devnet.rs + devnet_core + faucet/* +
    metrics(+otel) + witness_wire.rs + mcp_authorizer.rs + acp relay seams.
  crates/strangecoin-core (pure, 0 I/O, 4.0.0): types, serialize (canonical,
    txid = commitment #12), consensus (PoW, tail-emission ФОРМУЛА есть,
    активационного пути НЕТ; chain_id), state/{inner,sparse_merkle,witness
    (v1+v2, storage-sibling proofs),contract_storage}, vm/*, economics/*
    (emission; fee_market — фиксированные fees), governance/scip.rs
    (ConsensusVersion, ActivationHeight — механизм есть, on-chain
    signaling НЕТ), escrow (calldata codec), batch.
  crates/strangecoin-vm-wasm (0.3.0): wasmi =2.0.0, 13 host fns (вкл.
    sc.value), 7 precompiles 0x01..0x07 (ADR-0015), JSON ABI, gas metering,
    receipts/events.
  crates/strangecoin-net (0.2.0): noise XX + ChaCha20-Poly1305 + Ed25519
    auth, protocol/* (HELLO capabilities: Snapshot 0x10/Witness 0x20/
    WitnessV2 0x40; tags: snapshot 0x15/0x16, witness 0x17/0x18, ACP
    0x0E..=0x11 NEGOTIATE/TASK/SETTLE/REVOKE), acp/{handler,nonce,
    settlement (RealEscrowVault + escrow_submitter_v1), lifecycle
    (NEGOTIATED→TASKED→SETTLED|REVOKED|TIMEOUT, height-swept refunds)},
    gossip (erlay stub impl_id=0), sync_engine, snapshot/witness clients,
    AcpActivitySink, peer scoring + rate_limit_per_type.
  crates/strangecoin-storage (0.2.0): RocksDB =0.25.0, 7 CF (meta, blocks,
    state, transactions, contract_storage, state_history, mempool),
    SCHEMA_VERSION=2, O(1) индексы (txid→(height,index), hash→height,
    contract→storage_root), LRU, pruning window + archival, snapshot
    commitment-verified (file + wire).
  crates/strangecoin-mcp (0.2.0): McpServer (7 tools: get_block, get_balance,
    get_nonce, submit_tx, call_contract, estimate_fee, subscribe_events;
    4 resources: chain://tip|block/{h}|tx/{txid}|contract/{addr}), stdio +
    Noise-XX HTTP+SSE, Ed25519 signing (#23, V-43), pagination + size caps,
    session auth (submit_tx; AI-P07), EventBus subs ≤64/frame, spec pin
    2024-11-05 (ADR-0029), catalog codegen → sdk/catalog/catalog.json
    (Rust/TS/Python типы, AI-P09).
  crates/strangecoin-ui (0.2.0): design system — assets/design/tokens.toml
    v2 single source → gen_tokens.py → tokens.css + tokens_generated.rs;
    14+ компонентов light/dark, screens/{wallet,dashboard,tx_detail,
    agent_activity,settings}, WCAG AA gate (accessibility.rs + focus.rs,
    unified tests/token_contrast.rs), i18n .ftl en/ru/zh + key_map.toml,
    insta snapshots.
  crates/strangecoin-api (0.2.0): JSON-RPC 2.0 (axum =0.8.9) eth_* (10 read
    + 2 write) + sc_* (4) на :8545, WS /ws; AgentApiServer :9002 — 15 agent_*
    (вкл. agent_acpSend, session auth, BatchExecutor, height-TTL);
    explorer REST (8 routes, :8547) + rate limit + честные unavailable-флаги.
  crates/strangecoin-indexer (0.2.0): отдельная RocksDB, EventBus ingest,
    reorg rollback, GraphQL =7.0.17 (:8550) + WS, agentActivity +
    escrowLifecycle projections, INDEXER_FORMAT_VERSION=2.
  crates/strangecoin-wallet (0.1.0): BIP-39/44 (coin_type 1234' draft,
    SLIP-44 pending), HD keystore v2.0, ledger feature, node-identity
    (Ed25519) под feature.
  crates/strangecoin-sdk (0.1.0): RpcClient, Wallet, ContractFactory,
    AgentWallet/McpClient/AcpClient/AgentClient, devnet_core; байндинги
    sdk/typescript (ts-rs =12.0.1), sdk/python (pure runtime).
  crates/strangecoin-cli (0.1.0): cargo strangecoin new/test/deploy/verify/
    fuzz; sc devnet start|mine|fork; wallet-команды.
  tools/: devnet(+agent/), explorer/{backend,web}, agent-console, faucet
    (+web), web-kit (tokens.css + ts), metrics/dashboard.json, docs-site
    (mdBook 0.4.52, Pages CI: /, /explorer/, /console/, /faucet/).
  Тесты: 160 suites / 1453 passed / 0 failed; clippy -D warnings 0; soak
    397,553 inputs / 0 panics; web 21/27/16 + axe 0 critical; fuzz — 15
    nightly targets; инварианты 30/30 (#1..#30, docs/stage4/
    INVARIANTS_ENFORCED.md); THREAT_MODEL v4.0 (V-43..V-60 + V-MCP-01/02).
  Версии: root/core 4.0.0; net/storage/mcp/ui/api/indexer 0.2.0; vm-wasm
    0.3.0; wallet/sdk/cli 0.1.0. Теги: v1.1.0-stage1 … v4.0.0-stage4.
Известные прорехи (Stage 5 scope — закрываются промптами этого файла):
  - Fees фиксированы: FEE_SC_PER_GAS = 0 (AI-P06); agent_estimateTaskCost
    на fixed fees; EIP-1559 отсутствует (SCIP-0003 reserved).
  - AA протокола нет: batched tx — WASM-контракт (одна подпись, N вызовов);
    UserOperation mempool / EntryPoint / Bundler / paymaster отсутствуют;
    agent_sponsorTx — typed stub -32601 (ADR-0032 reserved).
  - EncryptedMempool — placeholder с Stage 1; MEV (frontrunning V-8,
    sandwich V-10) не митигирован.
  - SCIP: только документ-процесс (SCIP-0001) и ConsensusVersion/
    ActivationHeight типы; on-chain signaling, порог ≥75%, activation
    registry — НЕ реализованы.
  - Tail emission: формула есть (Stage 0), активационного пути
    (TAIL_EMISSION_ACTIVATION_HEIGHT через SCIP) нет.
  - Staking placeholder для Stage 7 отсутствует.
  - MCP: spec pinned 2024-11-05, upgrade-решение не зафиксировано;
    подписки не покрывают fee/UserOp-события (их пока нет).
  - ACP: direct P2P + relay через СВОЙ узел (agent_acpSend); relay через
    third peer (gossip, ADR-0034) отсутствует; agent devnet — одна
    in-process цепь + N идентичностей (ADR-0028 Amendment F pending).
  - UI: egui a11y — manual gates + vendored axe advisory; mobile
    strategy не решена (ADR-0033 reserved); fee/AA UX отсутствуют.
Принципы:
  - 1 промпт = 1 атомарный коммит, ID в сообщении, формат: «[S5-core-PNN |
    S5-mcp-PNN | S5-acp-PNN | S5-ui-PNN | S5-VER-PNN] <area>: <short
    description>».
  - Amendment-first (ОТЛИЧИЕ от Stage 4, урок BF-S4-P09): ADR (новый или
    аменд) и SCIP-документ закоммичены ОТДЕЛЬНЫМ коммитом ДО кодового
    коммита соответствующего промпта; проверка — git log --follow до
    первого кодового коммита; нарушение = гейт §3 #2, регрессия в
    S5-VER-P01.
  - Любое изменение консенсусных правил — SCIP + activation height
    (инвариант #21). Mainnet НЕ запущен: breaking-изменения допустимы до
    тега v5.0.0-stage5, каждое — явно в breaking-списке Changelog 5.0.0
    (прецедент Changelog 4.0.0).
  - Валидация на входе (размеры, подписи, nonce, replay, rate, gas) не
    ослабляется НИ одним промптом (DoD: 30/30 инвариантов + Stage 5
    кандидаты #31..#35, S5-VER-P01).
  - Determinism: outputs/tools/RPC/fee-прогнозы — pure functions от chain
    state; без wall clock/RNG; триггеры по height; таймауты height-based;
    крипто- арифметика — fixed-point, без float.
  - Pure core 0 I/O (CI source-gates) сохраняется; экономика — в
    core::economics (чистые функции), состояние (base_fee, депозиты) — в
    state; новые подсистемы — strangler-паттерн, монолит остаётся
    оркестратором.
  - Pin policy: новые deps — только pin `=`; криптография — audited
    crates (выбор в ADR); hand-written primitives запрещены (anti-goal).
  - Honesty rule: ни один RPC/MCP/UI не притворяется живым; stubs — typed
    errors со ссылкой на закрывающий промпт/Stage; hardcoded данные
    запрещены.
  - После каждого промпта: cargo check + cargo test --workspace green;
    clippy -D warnings green. Windows host preamble (PATH
    C:\msys64\mingw64\bin) обязателен перед cargo; root-чанки с -j 2
    (parallel-link gotcha, прецедент S3-P08/S4).
  - Логирование — только tracing; println! запрещён. Секреты — только в
    keystore (AES-256-GCM + PBKDF2) / env; в config не писать.
  - Запрещено обновлять Changelog/README/AGENTS.md о работе, для которой
    ещё нет коммита с файлами (урок retro §8.1, FBP10).
Сокращения: КГ — критерии готовности; FBP — зафиксированное отклонение;
  DoD — Definition of Done; А2A — agent-to-agent (= ACP, ADR-0030).
```

---

## 1. Карта зависимостей промптов

```
Precondition: тег v4.0.0-stage4 (annotated, S4-VER-P02)
                          │
   ┌──────────────────────┼───────────────────────────────┐
   │ CORE (экономика)     │ AGENT-ECONOMY                 │
   │                      │                               │
   │ S5-core-P01 (SCIP:   │ MCP TRACK                     │
   │  signaling+registry) │   S5-core-P03 ──→ S5-mcp-P01 ──→ S5-mcp-P02
   │   │   │   │   │      │        ↘ S5-ui-P01            │
   │   │   │   │   └→ S5-core-P07 (staking placeholder, ∥) │
   │   │   │   └→ S5-core-P04 (threshold mempool, ∥ P03) │
   │   │   └→ S5-core-P05 (AA core) ──→ S5-core-P06       │
   │   │        (EntryPoint/UserOp/bundler)   (paymaster  │
   │   │                                     + sponsorTx) │
   │   ├→ S5-core-P02 (tail emission activation)          │
   │   └→ S5-core-P03 (EIP-1559) ──┬→ S5-acp-P02          │
   │                              │                       │
   │ A2A/ACP TRACK                │                       │
   │   S5-acp-P01 (gossip relay,   │                       │
   │     после precondition, ∥ core)                       │
   │        ↓                       │                       │
   │   S5-acp-P01 + P03 + P06 ──→ S5-acp-P02 (fee-aware    │
   │                               ACP + multi-node devnet)│
   │                                                       │
   │ UI TRACK                                              │
   │   S5-core-P03 → S5-ui-P01 (fee UX)                    │
   │   S5-ui-P01 + S5-core-P05/P06 → S5-ui-P02 (AA UX)     │
   │   S5-ui-P01..P02 → S5-ui-P03 (mobile/a11y strategy)   │
   │                                                       │
   └── ВСЕ треки закрыты ──→ S5-VER-P01 (инварианты 30/30 +
                             threat model v5.0 +
                             amendment-first audit + Stage 6+ residuals)
                             ──→ S5-VER-P02 (DoD + Changelog 5.0.0 +
                                 tag v5.0.0-stage5)
```

Параллельность: S5-core-P02 ∥ P03 ∥ P04 ∥ P07 (все после P01); S5-acp-P01 — после precondition, параллельно core; UI-трек — после соответствующих core-бэкендов; MCP-трек — после P03 (mcp-P01 частично после P05/P06 для UserOp-инструментов).

---

## 2. Список промптов

### S5-core-P01. SCIP: on-chain signaling + activation registry

**Цель:** работающий governance-механизм активации консенсусных изменений (ARCHITECT §8.1): on-chain signaling, порог ≥75% по cumulative work, activation height registry. Фундамент для S5-core-P02..P05 — каждый консенсусный промпт Stage 5 активируется только через него.

**Контекст:** `core::governance/scip.rs` (Stage 1) имеет `ConsensusVersion` + `ActivationHeight` и `consensus_manager` переключает правила по высоте — но отсутствуют: сигналинг в блоках, подсчёт по окнам, registry активаций, RPC-видимость. SCIP-0001 — только документ. Все изменения консенсуса — через SCIP + activation height (инвариант #21, принцип эволюционируемости §1.6).

**Задачи:**

1. ADR-0037 «SCIP on-chain signaling + activation registry» (отдельный коммит ДО кода): семантика сигналинга — сигнальные биты SCIP-id в расширенном поле заголовка (pre-mainnet breaking, `format_version` bump, Changelog 5.0.0); окно 2016 блоков; порог ≥75% по **cumulative work** окном (не по числу блоков — mitigation selfish-спама сигналингом малыми блоками); подсчёт reorg-безопасный (окно закрывается по height, закрытое окно неизменно); активация — на фикс. высоте после порога; SCIP финален после активации (не отменяется, ARCHITECT §8.1).
2. SCIP-документы (Draft): `docs/SCIP/scip-0003-eip1559-activation.md`, `scip-0004-tail-emission-activation.md`, `scip-0005-threshold-mempool.md`, `scip-0006-aa-activation.md` (слот 0002 занят state_root SCIP — FBP в ADR-0037) — format по ARCHITECT §8.1 (yaml front-matter).
3. `core::governance`: чистые функции — подсчёт сигналинга по цепочке заголовков (property-based: окна, границы, пустые окна), `ActivationRecord { scip_id, consensus_version, activation_height }`, registry-структура; активации монотонны (кандидат-инвариант #35).
4. `consensus_manager`: источник правил — registry (existing `current_consensus_rules(height)` расширяется); повторная активация SCIP / отмена → reject.
5. Хранение: registry в RocksDB `meta` CF (node-слой, core остаётся 0 I/O); восстановление после рестарта из цепочки.
6. RPC: `sc_getScipStatus {scip_id}` → {текущее окно, поддержка %, activated, activation_height}; WS-подписка на смену активаций; CLI `sc scip list | status <id>`.
7. Devnet-режим: `sc devnet scip activate <id> --at <height>` — прямой override ТОЛЬКО chain_id=regtest/devnet (mainnet/testnet — только честный сигналинг; fail-closed тест).
8. Тесты: `tests/scip_signaling.rs` — сигналинг достигает порога → активация на H+delta; ниже порога → нет; reorg через границу окна не меняет закрытое окно; property-тесты подсчёта; двойная активация → reject; override только regtest.

**Артефакты:** ADR-0037, SCIP-0003..0006 (Draft), core::governance ext, consensus_manager ext, RPC/CLI, `tests/scip_signaling.rs`

**КГ:**
- [ ] Окно 2016 + порог ≥75% cumulative work + активация на фикс. высоте (property-тест)
- [ ] Reorg-безопасность закрытых окон (тест форком через границу)
- [ ] `sc_getScipStatus` детерминирован (golden, byte-identical)
- [ ] Devnet-override fail-closed вне regtest/devnet (тест)
- [ ] Активации монотонны, SCIP финален (двойная активация → reject)
- [ ] Коммит `[S5-core-P01] governance: SCIP on-chain signaling + activation registry`

---

### S5-core-P02. Tail emission activation (SCIP-0004 + activation height)

**Цель:** включить tail emission по активационному пути (ROADMAP Этап 5): постоянный security budget вместо обнуления награды (ARCHITECT §7.1) — «test: `block_reward_at_height` correct after `max_supply_pre_tail`».

**Контекст:** формула `block_reward_at_height(h, total_supply) = max(base_reward, tail_rate × total_supply)` реализована с Stage 0; отсутствует путь активации (условие включения tail-ветки) и e2e через SCIP-механизм. Параметры — genesis-константы (pre-mainnet), post-mainnet — SCIP.

**Задачи:**

1. ADR-0038 «Tail emission activation» (до кода): условие включения — explicit SCIP-0004 `activation_height` (выбирается: детерминированное управляемое включение vs событие `total_supply ≥ max_supply_pre_tail`; зафиксировать и обосновать; для devnet/regtest — малые высоты), `tail_rate = 0.6%/год` (Monero value), fixed-point арифметика (u128 intermediate, без float — determinism).
2. SCIP-0004: Draft → сигналинг на devnet/testnet через механизм S5-core-P01 — e2e: сигналинг → порог → активация → tail-ветка включается на высоте.
3. `core::economics::emission`: activation gate (чистая функция от height + genesis-константы), событие `TailEmissionActivated` (height-триггер, EventBus), accounting в `block_executor` (награда из активированной ветки).
4. Genesis-поля: `max_supply_pre_tail`, `tail_rate_num/den`, `TAIL_EMISSION_ACTIVATION_HEIGHT` (mainnet — TBD в genesis, фиксируется до mainnet freeze).
5. RPC/explorer: `sc_getEmissionInfo` → phase (initial/tail), `block_reward_at_height(h)` (детерминированный прогноз).
6. Property-тесты: total_supply=0, u64::MAX, u128-переполнения, переходная высота (награда до/после), инвариант #6 (награда сверх формулы → reject).

**Артефакты:** ADR-0038, SCIP-0004, core::economics ext, genesis-поля, RPC, тесты

**КГ:**
- [ ] Golden до/после перехода: `max(base, tail×supply)` корректна на переходной высоте
- [ ] E2E через SCIP-механизм P01 (сигналинг → активация → смена формулы на высоте)
- [ ] Property-тесты edge-cases green (0, u64::MAX, переполнения)
- [ ] Инвариант #6 не нарушен (награда > формулы → reject)
- [ ] Коммит `[S5-core-P02] economics: tail emission activation (SCIP-0004, activation height)`

---

### S5-core-P03. EIP-1559 dynamic base fee market (SCIP-0003)

**Цель:** динамический fee market (ARCHITECT §7.2): `base_fee` корректируется каждый блок по `gas_used / block_gas_limit`, комиссия распадается на burn + tip, инвариант #20 (`fee_burned + fee_to_miner = total_fees`) enforced в консенсусе.

**Контекст:** сейчас `FEE_SC_PER_GAS = 0` (AI-P06), `agent_estimateTaskCost` на фиксированных fees, `min_relay_fee` отсутствует — заменяется base fee floor. ROADMAP: multidimensional fees — research (не здесь). Параметры EIP-1559 — genesis-константы (pre-mainnet), post-mainnet — SCIP.

**Задачи:**

1. ADR-0039 + SCIP-0003 (до кода): формула `next_base_fee(parent, gas_used)` (target 50% gas, max change ±1/8 per block — EIP-1559-константы, fixed-point), floor base fee; burn = вывод из total_supply (честный accounting в state, null-адрес запрещён — anti-goal); tip → майнеру; выбор полей tx: `max_fee_per_gas` + `max_priority_fee_per_gas` (зафиксировать в ADR; pre-mainnet breaking, `format_version` bump, Changelog 5.0.0).
2. `core::economics::fee_market`: чистые функции — `next_base_fee`, `decompose_fee(total_fees) → (burned, miner)`, `validate_block_fees` (инвариант #20 — consensus enforcement, обновление строки #20 для EIP-1559-режима; S5-VER-P01 кандидат #31).
3. Header: `base_fee_per_gas` поле (breaking, формат-версия bump); `gas_used` уже есть.
4. Mempool: приоритизация по effective gas price (base + tip), RBF по tip, eviction по effective price; fee floor на insert.
5. RPC: `eth_gasPrice` (base + suggested tip), `eth_feeHistory` (percentiles из receipts — детерминированный расчёт), `eth_maxPriorityFeePerGas` (формула от последних N блоков, без wall clock); `agent_estimateTaskCost` → реальный VM dry-run × текущие base+tip (фиксированная константа удаляется, honesty closeout AI-P06).
6. Devnet-режим: `sc devnet` — фиксированные малые окна для быстрых ретаргетов fee (regtest-параметры genesis).
7. Тесты: base fee растёт/падает по demand (±1/8, floor), property-тест инварианта #20 (tamper → reject), RBF-замена по tip, burn accounting против state (total_supply уменьшается), golden vectors fee history, parity `eth_gasPrice` ↔ `agent_estimateTaskCost`.

**Артефакты:** ADR-0039, SCIP-0003, core::economics/fee_market, header/tx format bump, mempool ext, RPC, тесты

**КГ:**
- [ ] Base fee: ±1/8 per block + floor (property-тест на 1000-блочном прогоне)
- [ ] Инвариант #20 enforced в консенсусе (tamper-тест → reject блока)
- [ ] `eth_feeHistory`/`eth_gasPrice` — pure functions, golden byte-identical
- [ ] `agent_estimateTaskCost` на real fee market; константа `FEE_SC_PER_GAS` удалена (grep-гейт)
- [ ] Breaking (header + tx fee-поля) — в breaking-списке Changelog 5.0.0
- [ ] Коммит `[S5-core-P03] economics: EIP-1559 base fee market (SCIP-0003, burn+tip, invariant #20)`

---

### S5-core-P04. Threshold encryption mempool — MEV mitigation (SCIP-0005)

**Цель:** `EncryptedMempool` (ARCHITECT §7.4, §3.5): содержимое tx скрыто от майнера до включения в блок, расшифровка после N подтверждений — frontrunning (V-8) и sandwich (V-10) невозможны для participating tx.

**Контекст:** placeholder с Stage 1. ROADMAP-риск: DKG сложна → **v1: trusted key holder** (devnet/testnet ceremony), DKG — Stage 6+ honest residual (ADR + RESIDUAL_RISKS). Режим опциональный (`[mempool] encrypted_mode`, default off; консенсус-активация через SCIP-0005). Критичный дизайн-выбор: txid/commitment и fee-bid модель для ciphertext-пути.

**Задачи:**

1. ADR-0040 + SCIP-0005 (до кода): фиксация v1-семантики — (a) envelope: открытая часть {fee bid (max_fee/tip), размер, chain_id, nonce-commitment} + шифрованный payload (AEAD ChaCha20-Poly1305 — reuse, no new crypto); (b) commitment: `txid = blake3(ciphertext || salt)` (инвариант #12 расширяется на ciphertext-путь); (c) decrypt timing: включённая ciphertext-tx расшифровывается после N подтверждений (height-based), при невалидной расшифровке — tx не исполняется, майнер теряет её fee (экономический штраф; v1 честное ограничение: PoW без slashing — задокументировать); (d) key holder v1 — node keystore subkey (компрометация = V-61 residual).
2. `core::mempool::encrypted` (pure части: кодек envelope, правила приёма — size caps, dedup по ciphertext-txid, nonce-commitment) + node-слой: пул, реле ciphertext через gossip (rate-limit bucket reuse), расшифровщик (trusted holder path).
3. Валидация на входе не ослабляется: size caps, replay (по ciphertext-txid), fee floor (P03) — до расшифровки; подпись/nonce/balance — после расшифровки.
4. Consensus: блок может включать ciphertext-tx (правила включения: fee bid открыт, payload sealed); исполнение — post-decrypt; invalid-decrypt → помеченный receipt (status SealedInvalid — честный, не «success»).
5. Fuzz: envelope decoder, oversize, malformed AEAD-таги; peer penalty за мусор.
6. Тесты: изоляция — майнер/майнинг-путь не может прочитать payload до границы N (тест изоляции через mock-расшифровщик); e2e devnet с encrypted_mode on: seal → include → decrypt-after-N → exec; replay по ciphertext-txid → reject; malformed → fail-closed + peer score.

**Артефакты:** ADR-0040, SCIP-0005, core::mempool/encrypted, node wiring, fuzz targets, THREAT_MODEL V-61, тесты

**КГ:**
- [ ] v1-семантика (fee bid открыт, payload sealed, decrypt-after-N, штрафы) зафиксирована в ADR-0040 ДО кода
- [ ] Изоляция: содержимое недоступно майнинг-пути до включения+расшифровки (тест)
- [ ] Replay/dup по ciphertext-commitment (расширение #12, тест tamper → reject)
- [ ] Malformed/oversize → fail-closed + peer penalty; invalid-decrypt → честный receipt, не success
- [ ] DKG — honest residual Stage 6+ (ADR + RESIDUAL_RISKS_STAGE6_PLUS)
- [ ] Коммит `[S5-core-P04] mempool: threshold encryption (MEV mitigation, SCIP-0005, v1 trusted key holder)`

---

### S5-core-P05. Account Abstraction: UserOperation mempool + EntryPoint + Bundler (SCIP-0006)

**Цель:** ERC-4337-analog (ARCHITECT §7.6) протокольным слоем: `UserOperation` mempool (отдельный от tx), `EntryPoint`-препкомпиляция, `Bundler`-роль, session keys, social recovery, gas в любом токене (через paymaster — P06). Закрывает BACKLOG-строку «AA protocol-level».

**Контекст:** Stage 4 дал только batched tx через WASM-контракт. EntryPoint как precompile 0x08 — расширение списка ADR-0015 = consensus change → SCIP-0006 + activation height (механизм P01). secp256k1-EOA остаются; account-контракт валидирует собственной логикой (agent identity = wallet identity, ADR-0028).

**Задачи:**

1. ADR-0041 + SCIP-0006 (до кода): `UserOperation` формат (sender, nonce, initCode/create, callData, gasLimits {validation, execution}, maxFeePerGas, maxPriorityFeePerGas (согласовано с P03), paymasterAndData, signature) — canonical serialization, `format_version`; EntryPoint: precompile 0x08 vs system-contract (выбрать в ADR по критериям gas-детерминизма и audit-поверхности); правила репутации bundler/paymaster.
2. `core`: UserOp типы + кодек + golden vectors; EntryPoint validation rules (pure): делегированная sig-валидация через account-контракт (staticcall), bounded gas на validateUserOp (anti-DoS), precompile dispatch в VmExecutor.
3. `UserOperationMempool`: отдельный пул (impl `MempoolTrait`), правила приёма — размер, fee ≥ base fee floor (P03), paymaster deposit ≥ gas limit (solvency pre-check, кандидат-инвариант #33), `MAX_PENDING_USEROPS`, RBF-аналог по fee; изоляция от tx mempool (кандидат #32).
4. Bundler: нодовая роль opt-in (`[aa] bundler_enabled`, default off): сборка UserOps → bundle через EntryPoint в одну tx, честный gas-учёт.
5. Примеры контрактов (`templates/` + `examples/`): session-key validator (scope: target+method, TTL height-based), social recovery multisig (guardians + threshold), токен-paymaster хук (v1 — заготовка для P06); шаблон `cargo strangecoin new --account`.
6. RPC: `eth_sendUserOperation`, `eth_getUserOperationByHash`, `eth_getUserOperationReceipt`, `sc_getUserOpPool`; совместимость `agent_signAndSubmitBatch` с UserOp-путём (выбор в ADR; batch-семантика не ломается).
7. Тесты: UserOp → bundle → block → receipt e2e; malicious account (validation gas-грабёж) — bounded; paymaster insolvency → reject; session key вне scope → reject; social recovery flow; спам UserOp mempool → лимиты; активация EntryPoint 0x08 через SCIP-0006 на высоте (e2e через P01).

**Артефакты:** ADR-0041, SCIP-0006, core types+rules, mempool ext, bundler, примеры контрактов, RPC, тесты

**КГ:**
- [ ] EntryPoint precompile 0x08 активируется через SCIP-0006 activation height (e2e)
- [ ] UserOp mempool изолирован от tx mempool (кандидат #32, тест)
- [ ] Paymaster solvency pre-check enforced (insufficient deposit → reject)
- [ ] Validation gas bounded (malicious account тест); session keys + social recovery e2e на devnet
- [ ] Bundler opt-in (default off, конфиг-гейт); batch-семантика не сломана (регресс `agent_signAndSubmitBatch`)
- [ ] Коммит `[S5-core-P05] aa: UserOperation mempool + EntryPoint + bundler (SCIP-0006)`

---

### S5-core-P06. Paymaster full impl + `agent_sponsorTx` real (ADR-0032)

**Цель:** закрыть honesty-stub `-32601`: реальный paymaster (ADR-0032, слот зарезервирован BACKLOG §5) поверх P05 EntryPoint + V-48 mitigation (per-agent quota + rate limit + deposit floor) — спонсируемые tx для zero-balance агентов.

**Контекст:** `agent_sponsorTx` — typed stub (AI-P06); UI-P05/консоль отображают stub-статусы. Политика спонсорства (кто/сколько/под что) — конфигурируемая; квоты height-based (determinism, не wall-clock).

**Задачи:**

1. ADR-0032 «Stage 5 paymaster design» (слот зарезервирован; ДО кода): интерфейс контракта — `deposit/withdraw`, `sponsor policy hook` (whitelist агентов, per-agent quota per height-window, max gas per op, allowed-methods scope), `postOp` (gas-actual учёт: overestimate → refund депозита, underestimate → досписание), deposit floor + alert.
2. PaymasterContract (example + шаблон): WASM-контракт поверх EntryPoint; политика v1 — whitelist + daily quota (height-window) + max gas.
3. API: `agent_sponsorTx` — real path (session auth reuse AI-P06, sponsor через paymaster с policy-проверкой), typed errors `QuotaExceeded` / `PaymasterInsolvent` / `PolicyDenied`; stub-ветки удаляются (honesty closeout).
4. SDK/консоль: sponsor-флоу в cookbook `docs/agents/cookbook.md` (e2e: агент без SC выполняет задачу со спонсором), stub-статусы в UI-P05-наследии и agent console заменяются живыми данными (координация с S5-ui-P02 — гейт отображения после этого промпта).
5. Faucet: `faucet fund-paymaster` (devnet-режим депозита paymaster hot-wallet'ом).
6. Тесты: quota exhaustion → QuotaExceeded; drain-атака N спонсируемых op → deposit floor удержан; postOp gas-actual (over/under-estimate); e2e agent→paymaster→ACP task→sponsored settle (совместно с S5-acp-P02 сценарием, здесь — без-relay вариант).

**Артефакты:** ADR-0032, paymaster контракт + hook, `agent_sponsorTx` real, UI/консоль closeout, faucet-режим, тесты

**КГ:**
- [ ] `agent_sponsorTx` выполняет реальную спонсируемую UserOp (e2e, zero-balance agent)
- [ ] V-48 mitigation: quota + rate limit + deposit floor (тест каждого)
- [ ] PostOp gas-actual accounting корректен (over/under-estimate тесты)
- [ ] Все `-32601`-stub-ветки удалены (grep-гейт), UI показывает live-статус
- [ ] Коммит `[S5-core-P06] aa: real paymaster + agent_sponsorTx live (ADR-0032, V-48 mitigation)`

---

### S5-core-P07. Staking infrastructure placeholder (Stage 7 prep)

**Цель:** типы и skeleton для PoS (ROADMAP Этап 5 «Staking infrastructure placeholder»): `ValidatorSet` trait, `ValidatorDeposit` tx type, депозиты записываются, награды/слэшинг НЕ активны — подготовка Stage 7 без его анти-голов (Casper FFG/BLS — Stage 7).

**Контекст:** ARCHITECT §7.5: min stake 1000 SC, max 5% — genesis-константы, post-mainnet через SCIP. `sc_getValidatorSet` сейчас отвечает «PoW-only» заглушкой (S4-core-P01) — заменяется честным списком депозитов с `pos_active: false`.

**Задачи:**

1. ADR-0042 (до кода): `ValidatorSet` trait (core), `ValidatorDeposit` tx type (новый тип = consensus change; включить в SCIP-0006-пакет активаций или выделить SCIP-0007 — выбрать по нумерации, зафиксировать), genesis-константы min/max stake.
2. `core::economics::staking`: типы (Deposit, WithdrawalIntent, SlashingCondition enum — неактивны), чистые функции учёта депозитов в state (staking ledger в state root — инвариант #19), v1-семантика: вывод свободный (стейкинг не активен — честно; блокировка вводится Stage 7-активацией).
3. RPC: `sc_getValidatorSet` — реальные депозиты + `pos_active: false` (замена заглушки, honesty); `sc_getDeposit {addr}`.
4. Тесты: депозит recorded в state root (e2e + дифференциальный root), вывод, conservation property-тест (награды не возникают, балансы сохраняются), сериализация golden, unknown-тип до activation height → reject (гейт activation).

**Артефакты:** ADR-0042, core::staking skeleton, tx type, genesis-константы, RPC, тесты

**КГ:**
- [ ] `ValidatorDeposit` tx валидируется и записывается; состояние — в state root (инвариант #19, дифференциальный тест)
- [ ] Conservation: награды/слэшинг не возникают (property-тест)
- [ ] `sc_getValidatorSet` честный: депозиты + `pos_active=false` (замена «PoW-only»-заглушки)
- [ ] До activation height tx-тип reject (гейт, тест)
- [ ] Коммит `[S5-core-P07] staking: infrastructure placeholder (ValidatorSet, deposits, Stage 7 types)`

---
### S5-mcp-P01. MCP economy toolset: fee estimation, fee history, UserOp/paymaster tools

**Цель:** MCP-инструменты экономики Stage 5: LLM-агент видит и считает реальные комиссии (EIP-1559), статусы UserOps и paymaster-квоты — agent-native fee UX поверх S5-core-P03/P05/P06.

**Контекст:** 7 tools + 4 resources существуют (AI-P02/P07); fee-данные теперь реальные (P03); появились UserOp/paymaster (P05/P06). Catalog codegen (AI-P09) — single source; ручные name-литералы запрещены. Determinism #23: fee-прогнозы — детерминированная формула от parent block, не «мнение» и не wall clock.

**Задачи:**

1. ADR-0029 Amendment 15 (до кода): расширенный toolset — `estimate_fee {to, data, gas_limit}` → `{base_fee, suggested_tip, max_fee}` (из `fee_market` pure), `fee_history {blocks}` → paginated, `get_userop_status {hash}`, `paymaster_quote {agent, op}` → quota/депозит/sponsor-вердикт, `submit_userop` (write — session auth reuse AI-P07, fail-closed); resources: `chain://fees`, `chain://userop/{hash}`, `chain://paymaster/{addr}`.
2. Каталог: codegen-расширение (Rust/TS/Python константы + `sdk/catalog/catalog.json`), mcp_catalog_sync-гейт расширяется.
3. Determinism: все новые tools — pure от chain state; тест byte-identical повтор; fuzz-цель `mcp_determinism` расширена новыми путями.
4. Тесты: round-trip с in-process MCP-клиентом + env-gated `mcp-cli` (прецедент CI AI-P07); `submit_userop` без session → `-32002`; pagination `fee_history`; parity `estimate_fee` ↔ `eth_feeHistory`/`agent_estimateTaskCost` (значения совпадают).
5. Cookbook: fee-aware agent example (`docs/agents/cookbook.md` — агент оценивает стоимость задачи до negotiate).

**Артефакты:** ADR-0029 Am.15, mcp tools/resources, catalog codegen, тесты, cookbook

**КГ:**
- [ ] Новые tools/resources детерминированы (byte-identical, fuzz-рука расширена)
- [ ] `submit_userop` session-gated fail-closed (тест без session → typed error)
- [ ] Каталог: codegen single source, ручные литералы отсутствуют (grep-гейт)
- [ ] Parity-тест: `estimate_fee` == `agent_estimateTaskCost` == `eth_feeHistory`-расчёт
- [ ] Коммит `[S5-mcp-P01] mcp: economy toolset (fee estimation, fee history, userop, paymaster)`

---

### S5-mcp-P02. MCP spec upgrade decision + fee/UserOp subscriptions

**Цель:** решение по версии MCP-спецификации (BACKLOG §5: «post-2024-11-05, ADR-0029 amendment when MCP spec stabilizes») + расширение подписок: fee-дельты, UserOp lifecycle.

**Контекст:** pin 2024-11-05 (ADR-0029). Спецификация MCP эволюционировала (streamable HTTP transport vs HTTP+SSE, protocol version negotiation). Решение upgrade vs stay pinned — по критериям: совместимость клиентов (Claude/mcp-cli), аудит-поверхность, supply chain, стоимость миграции. Honest scope: решение «оставаться на пине» — легитимно, если зафиксированы критерии будущего апгрейда.

**Задачи:**

1. ADR-0029 Amendment 16 (до кода): evaluation matrix текущих MCP-ревизий vs pin; решение + обоснование; в случае upgrade — транспорт-план (stdio сохраняется; streamable HTTP — опционально к SSE, не breaking для существующих клиентов; protocol version negotiation), совместимость Ed25519-signing envelope + session auth.
2. Реализация решения: если upgrade — transport + version negotiation; если pin — только подписки-расширение (honest FBP в spec).
3. Подписки: `subscribe_events` расширение — fee/base_fee deltas (после каждого блока, bounded frames — прецедент AI-P07), UserOp lifecycle (submitted→pooled→bundled→included/rejected), escrow-подписки дополняются fee-контекстом (parity с indexer projections AI-P08/S4-ui-P02).
4. `mcp-cli` reference client round-trip — под выбранную версию (CI env-gated precedent).
5. Тесты: transport parity (если upgrade), notification ≤1 frame после блока, backpressure drop+resub-hint (reuse AI-P07), determinism подписок (height-ordered), V-43/V-46 regression (signing/session не ослаблены).

**Артефакты:** ADR-0029 Am.16, transport/subscription impl, `docs/spec/mcp_server.md` v1.4, тесты

**КГ:**
- [ ] Решение по spec-версии зафиксировано с матрицей, критериями и обоснованием (ADR-0029 Am.16)
- [ ] Подписки fee/UserOp ≤1 кадра, backpressure не блокирует consensus
- [ ] V-43/V-46 regression green (signing/session-auth не ослаблены)
- [ ] `mcp-cli` round-trip green на выбранной версии (CI/env-gated)
- [ ] Коммит `[S5-mcp-P02] mcp: spec upgrade decision + fee/userop subscriptions`

---

### S5-acp-P01. ACP-over-gossip relay через third peer (ADR-0034)

**Цель:** A2A-связность агентов без прямого Noise-соединения: релей подписанных ACP-конвертов через третьих пиров поверх gossip (BACKLOG §5 «Wire ACP-over-gossip relay», research→design→impl).

**Контекст:** сейчас — direct P2P + relay через СВОЙ узел (`agent_acpSend`, AI-P09). Гап: агенты за NAT/без прямого соединения не могут торговаться. Relayed ACP требует: сохранение подписи source-agent, инвариант #25 (replay/nonce) на relay-пути, защиту от poisoned relay (кандидат V-65). Протокол поверх Stage 2 transport (anti-goal: plain TCP).

**Задачи:**

1. ADR-0034 «Relayed ACP design» (слот зарезервирован BACKLOG §5; ДО кода): relay-конверт `{source_signed_acp, relay_path[], hop_limit}`; доставка best-effort vs acked (выбрать); discovery — relay-capable пиры анонсируют capability bit в HELLO (расширение диапазона Stage 2 caps); nonce per `(agent_id, counterparty)` проверяется конечным получателем независимо от пути; отдельный rate-limit bucket; scoring за мусор/loops.
2. Wire: `MessageType::AcpRelay` (следующий свободный тег после 0x11 — координация с реестром тегов; зафиксировать в коммите), codec + capability + round-trip тесты; max hop (например 3); loop-detection (дубликат в path → drop + penalty).
3. Handler: проверка подписи источника ДО любого processing; relay-сообщение без валидной source-подписи → reject + peer score; replay через relay → reject (parity с direct-путём AI-P03).
4. SDK: `AcpClient` relay-режим (отправка через relay-пиров, автоматическое обнаружение; честный fallback direct при отсутствии relay-пиров).
5. Тесты: `tests/acp_relay.rs` — A→relay C→B сессия parity с direct (negotiate→task→settle on-chain идентичен); forged source signature → reject; replay через relay → reject; hop_limit exceed → drop; loop path → drop; e2e 3-агентная сессия через relay с real on-chain settle.
6. THREAT_MODEL: V-65 (poisoned relay/eclipse через relay-подсетку) + митигации (source-sig, path transparency, hop limit, scoring).

**Артефакты:** ADR-0034, net protocol/relay, acp handler ext, SDK, `tests/acp_relay.rs`, THREAT_MODEL V-65

**КГ:**
- [ ] Direct-vs-relay parity: идентичный on-chain исход (тест-пара с AI-P03 direct-семантикой)
- [ ] Forged/replay/loop/hop-exceed → fail-closed + scoring (тесты каждого)
- [ ] Отдельный rate-limit bucket; relay-спам не вытесняет другой трафик (тест)
- [ ] V-65 задокументирован и митигирован (source-sig + path transparency + hop limit)
- [ ] Коммит `[S5-acp-P01] acp: gossip relay via third peer (ADR-0034, parity + anti-abuse)`

---

### S5-acp-P02. Fee-aware ACP + multi-node P2P agent devnet (ADR-0028 Amendment F impl)

**Цель:** (a) A2A-экономика на реальном fee market: `agent_estimateTaskCost` = EIP-1559 dry-run + escrow + sponsor-квота; (b) закрыть ADR-0028 Amendment F: multi-node P2P agent devnet — N реальных нод с Noise P2P, конвергенцией tip, ACP-bootstrap.

**Контекст:** ADR-0028 Am.F (BACKLOG §5): «research → design before implementation» — design-часть отдельным коммитом ДО кода. Devnet сейчас — одна in-process цепь + N агент-идентичностей (AI-P05, честная реклассификация BF-S4-P05). Fee-расчёт — на фиксированной константе (закрывается P03); sponsor — P06; relay — S5-acp-P01 (все три — гейты этого промпта).

**Задачи:**

1. ADR-0028 Amendment F (design-уточнение, коммит ДО кода): multi-node devnet — топология (N нод, seed-list, порты), детерминизм (timestamp = height × fixed_delta, прецедент P04-devnet; snapshot-старт для идентичности повторных прогонов), ACP-bootstrap (peers из devnet-seed, relay-пирах), faucet-фандинг агентов выделенной нодой.
2. Fee-aware ACP: `agent_estimateTaskCost` → `{gas_estimate (VM dry-run), base_fee, suggested_tip, escrow_cost, sponsor_quote (если paymaster)}` — детерминированный расчёт; `ACP_NEGOTIATE` опционально включает `fee_quote` с deadline-height (срок оферты — height-based, determinism).
3. Sponsored settlement: escrow settle/revoke с paymaster-спонсорством (zero-balance агент завершает сделку) — интеграция P06 через `agent_sponsorTx`-путь.
4. CLI: `cargo strangecoin agent devnet --nodes N --agents M --fund SC` — multi-node режим; флаг `--single` сохраняет P04/AI-P05-поведение (back-compat).
5. Тесты: tip convergence ≤ N блоков после майна; 3-агентный ACP task chain ACROSS nodes (A на node-1, B на node-2, C на node-3) с relay-путём (S5-acp-P01) и sponsored settle; upgrade `tests/agents_three_party.rs` → multi-node вариант (старый in-process — остаётся fast-path); parity `agent_estimateTaskCost` ↔ MCP `estimate_fee` (P03/P05/P06-значения согласованы).
6. Runbook: `tools/devnet/agent/` multi-node section (порты, seed, troubleshooting).

**Артефакты:** ADR-0028 Am.F, `agent_estimateTaskCost` real, CLI multi-node devnet, тесты, runbook

**КГ:**
- [ ] Design-коммит ADR-0028 Am.F строго ДО кода (amendment-first, §3 #2)
- [ ] N-нодный devnet: tip converges, ACP работает cross-node (e2e)
- [ ] 3-agent task chain: два escrow, sponsored settle, relay-путь — green
- [ ] `agent_estimateTaskCost` parity с MCP `estimate_fee` (значения совпадают, тест)
- [ ] Коммит `[S5-acp-P02] acp: fee-aware ACP + multi-node agent devnet (ADR-0028 Am.F)`

---

### S5-ui-P01. Fee market UI (egui + web)

**Цель:** fee-UX на всех поверхностях: send-флоу с base fee/priority fee и пресетами, fee history в explorer, burn/tip decomposition в tx detail, fee-поля в activity feed — поверх реального fee market (P03).

**Контекст:** данные P03 реальны; дизайн — single source tokens.toml (S4-ui-P04 pipeline, генерация в egui+CSS без ручных дублей); i18n 100% en/ru/zh; a11y-гейты те же (unified AA gate, axe 0 critical). Пресеты fee — детерминированные формулы (не «предсказания»), parity с RPC.

**Задачи:**

1. egui wallet send: поля `max_fee`/`tip` с пресетами low/standard/high (формулы от fee_history — детерминированные), estimate от `estimate_fee`, предупреждение о недооценке; tx detail — burn/tip decomposition; dashboard — gas gauge блока.
2. Explorer (web): fee-страница (base fee динамика, burn total, reward split), block page — gas used/target, tx page — fee breakdown (burned/tip).
3. Console: activity feed — fee-поля, escrow inspector — fee_quote из ACP_NEGOTIATE.
4. Faucet web: fee-подсказка (спонсируется ли faucet-перевод).
5. Дизайн: новые компоненты (fee-chart, gauge) — через tokens.toml pipeline; без ручных palette-исключений (grep-гейт allowlist — прецедент S4-ui-P04).
6. i18n + a11y: ключи en/ru/zh 100%, axe 0 critical, contrast AA единый гейт.
7. Тесты: обновлённые snapshots (осознанный diff-ревью в коммите), component tests, axe CI, e2e smoke против devnet fee market; parity-тест пресетов ↔ `eth_feeHistory`.

**Артефакты:** egui screens ext, 3 SPA updates, tokens additions, тесты

**КГ:**
- [ ] Fee-пресеты детерминированы (pure formula), parity с `eth_feeHistory` (тест)
- [ ] Burn/tip decomposition видна в tx detail (egui + web)
- [ ] i18n 100% en/ru/zh; axe 0 critical; contrast AA — единый гейт green
- [ ] Токены без ручных дублей (grep-гейт)
- [ ] Коммит `[S5-ui-P01] ui: fee market UX (send presets, fee history, burn/tip breakdown)`

---

### S5-ui-P02. AA UX: session keys, social recovery, sponsored tx, UserOp lifecycle

**Цель:** UI-слой для AA (P05/P06): управление session keys, social recovery визард, спонсируемые tx, UserOp-статусы в explorer/console — замена Stage 4 stub-статусов live-данными.

**Контекст:** stub-статусы Stage 4 (UI-P05, agent console) заменяются после S5-core-P06 (гейт). Honesty: не-активные ветки (например recovery без guardians) — честные unavailable-состояния, никакой имитации. Дизайн/i18n/a11y — гейты S5-ui-P01.

**Задачи:**

1. egui: экран session keys (создание с scope + TTL height-based, отзыв, список активных), social recovery визард (guardians, threshold, подтверждение recovery), settings — paymaster quota/депозит.
2. Explorer: UserOp страницы (lifecycle submitted→pooled→bundled→included/rejected), sponsor-бейдж в tx detail, paymaster адрес-страница (депозит, квота, политика).
3. Console: activity feed — sponsor-контекст, UserOp-фильтр; playground — `submit_userop` через MCP/RPC (read-only по умолчанию; write — только с явно введённым session, прецедент S4-ui-P02 playground).
4. Тесты: component + axe + i18n + snapshot; e2e adapter-level: session key создана→использована→отозвана через UI-бэкенд-сейм; social recovery devnet-flow; 0 stubs в production-строках (grep).

**Артефакты:** egui screens ext, explorer/console updates, тесты

**КГ:**
- [ ] Session key lifecycle через UI (e2e adapter-level), scope/TTL видны и height-based
- [ ] Social recovery визард проходит devnet-flow (guardians threshold)
- [ ] UserOp lifecycle + sponsor badge — live данные, 0 stubs (grep-гейт)
- [ ] A11y/i18n гейты green (unified AA + axe 0 critical + catalogs 100%)
- [ ] Коммит `[S5-ui-P02] ui: AA UX (session keys, recovery, sponsored tx, userop lifecycle)`

---

### S5-ui-P03. Mobile UI strategy (ADR-0033) + egui accessibility maturity decision

**Цель:** зафиксировать две стратегии: ADR-0033 «Mobile UI strategy» (Tauri Mobile vs React Native vs native vs PWA-first) и решение по egui a11y maturity (ADR-0031 amendment: upgrade pin vs manual gates vs Tauri+Web migration). Stage 5 — решение + bounded spike, НЕ полная мобильная реализация (honest scope, BACKLOG §5: mobile — 5+).

**Контекст:** BACKLOG §5: «Mobile UI | 5+ | ADR-0033» и «egui accessibility maturity migration | 5+ | ADR-0031 amendment или новый ADR». egui a11y сейчас — vendored axe (advisory) + manual checklist + WCAG AA gate; вопрос зрелости accesskit-интеграции в новых eframe/egui версиях — критичен для долгосрочной WCAG-перспективы desktop-ноды.

**Задачи:**

1. ADR-0033 (до кода): критерии (a11y maturity, i18n, reuse design tokens/web-kit, supply chain, Rust-стек, стоимость), матрица кандидатов (Tauri Mobile / React Native / native Kotlin+Swift / PWA-first на существующих SPA), решение + roadmap; honest: если «PWA-first + wrapper spike» — обосновать; если откладывается до Stage 6 — критерии готовности.
2. ADR-0031 Amendment H (нумерация — следующий по факту текущих амендов): egui a11y maturity — обзор текущего пина (=0.22.0) vs новых версий (accesskit): upgrade-стоимость (breaking) vs manual gates; решение + критерии миграции; если upgrade отложен — residual в RESIDUAL_RISKS_STAGE6_PLUS.
3. Spike (код, bounded): responsive web pass на explorer/console (мобильные брейкпоинты, PWA manifest) — полезно независимо от решения ADR-0033; НЕ «mobile app».
4. Если решение ADR-0033 включает wrapper: Tauri Mobile skeleton (CI-сборка, experimental пометка, без публикации).
5. Тесты: responsive smoke (viewport assertions), PWA manifest-валидность; a11y-гейты не деградировали (axe/contrast).

**Артефакты:** ADR-0033, ADR-0031 Am.H, responsive/PWA pass, (optional) Tauri skeleton, тесты

**КГ:**
- [ ] ADR-0033 принят с матрицей и roadmap; решение честное (без обещаний «мобильное приложение скоро»)
- [ ] ADR-0031 Am.H фиксирует a11y-решение с критериями апгрейда/миграции
- [ ] Responsive pass: mobile-брейкпоинты green (smoke), axe не деградировал
- [ ] Tauri spike (если есть) — CI собирает, experimental помечен
- [ ] Коммит `[S5-ui-P03] ui: mobile strategy (ADR-0033) + egui a11y maturity (ADR-0031 Am.H) + responsive spike`

---

### S5-VER-P01. Регрессия 30 инвариантов + threat model v5.0 + amendment-first audit + Stage 6+ residuals

**Цель:** верификационный промпт (прецедент S4-VER-P01): регрессия всех инвариантов, актуализация threat model, Stage 6+ residuals, и ОБЯЗАТЕЛЬНЫЙ amendment-first аудит (BACKLOG §5 — процессный долг Stage 5).

**Контекст:** инварианты 30/30 (Stage 0-4, `docs/stage4/INVARIANTS_ENFORCED.md`) не должны быть ослаблены; Stage 5 добавляет консенсусную поверхность (fee market, AA, SCIP, sealed mempool) и agent-economy (MCP/ACP relay). Выполняется СТРОГО после всех прочих промптов (гейт §3 #5).

**Задачи:**

1. `docs/stage5/INVARIANTS_ENFORCED.md`: 30 baseline + Stage 5 кандидаты — **#31 fee invariant live** (fee_burned + fee_to_miner = total_fees enforced в консенсусе EIP-1559-режима; обновление #20-строки), **#32 UserOp mempool isolation** (отдельный пул, EntryPoint-only исполнение), **#33 paymaster solvency-before-inclusion**, **#34 ciphertext commitment** (txid = commitment на sealed-пути; replay/dedup до расшифровки), **#35 SCIP activation monotonicity** (высоты не отменяются, SCIP финален). Каждый — evidence (тест/fuzz/CI).
2. `docs/stage5/THREAT_MODEL_STAGE5.md`: V-61..V-66+: threshold key holder abuse (P04), bundler censorship (P05), base fee manipulation via gas-spam (P03), paymaster quota bypass (P06, расширение V-48), poisoned relay / relay-eclipse (S5-acp-P01, V-65), SCIP signaling spam (P01). Обновить `docs/security/THREAT_MODEL.md` → v5.0.
3. `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`: DKG (threshold keys), batch auctions/PBS/multidimensional fees (research), ZK-ACP (ADR-0035), Go/Java/C++ SDK, mobile full impl (после ADR-0033), TLA+ network/ACP spec (Stage 6), PoS Stage 7 (перенос ROADMAP Этап 7), SCIP-0001 ceremony, BUG-S1-013/015.
4. **Amendment-first аудит** (гейт BACKLOG §5): для КАЖДОГО Stage 5 ADR/аменда/SCIP — `git log --follow`: аменд-коммит строго ДО первого кодового коммита промпта; таблица соответствия (промпт → ADR-коммит → код-коммит); нарушения — фикс до тега.
5. Determinism checklist Stage 5: fee predictions (RPC/MCP/agent_*), SCIP signaling, ACP fee_quotes, UserOp TTL, faucet (ops-изоляция wall-clock) — без «не проверено».
6. Полный регресс: `cargo test --workspace` + clippy + fuzz-дым (15+ nightly targets) + web (axe/vitest) + soak — зафиксировать счётчики (база 160 suites/1453 passed).

**Артефакты:** `docs/stage5/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE5,RESIDUAL_RISKS_STAGE6_PLUS}.md`, THREAT_MODEL v5.0

**КГ:**
- [ ] 30 baseline green с evidence; кандидаты #31..#35 задокументированы с evidence
- [ ] Threat model v5.0: каждый новый вектор — mitigation или явный residual
- [ ] Amendment-first: 100% Stage 5 ADR/амендов/SCIP коммитом ДО кода (таблица с хэшами)
- [ ] Determinism checklist заполнен без «не проверено»
- [ ] Полный регресс green, цифры зафиксированы в документе
- [ ] Коммит `[S5-VER-P01] verify: stage5 invariants (30+N), threat model v5.0, amendment-first audit, stage6+ residuals`

---

### S5-VER-P02. DoD-верификация Stage 5 + Changelog 5.0.0 + тег `v5.0.0-stage5`

**Цель:** закрыть Stage 5 (прецеденты S3-P15/S4-VER-P02): DoD-сверка, honesty-аудит, версии, annotated tag, release-проверка.

**Контекст:** выполняется строго после S5-VER-P01. Тег — только при 100% критериев; «done» — только через тег (retro §8.1).

**Задачи:**

1. DoD-таблица (mapping §4 этого файла на ROADMAP Этап 5 + BACKLOG §5): каждый критерий → evidence (коммит/тест/CI) → статус; отклонения — FBP явно.
2. Honesty-аудит Stage 5: grep-гейты — 0 hardcoded fee/квот в production путях; закрытые stubs (`agent_sponsorTx`, `sc_getValidatorSet`) — live; оставшиеся stubs — typed со ссылкой на Stage 6/7; README бейджи соответствуют фактам.
3. `Changelog.md`: секция `## 5.0.0 — Economy (tail emission activation, EIP-1559, threshold mempool, AA + paymaster) + agent-economy (MCP tools, ACP relay, fee/AA UI)`; breaking-список (header base_fee, tx fee-поля, UserOp/EntryPoint 0x08, SCIP-активации, ACP relay tag) — pre-mainnet.
4. Версии: root/core `5.0.0` (consensus changes); затронутые крейты — по семантике (net/mcp/ui/api — 0.3.0; storage — 0.3.0 при schema-изменениях; wallet/sdk/cli — 0.2.0 если затронуты); path-dep requirements синхронизированы (прецедент S4-VER-P02).
5. Tag: annotated `v5.0.0-stage5`; release pipeline — прецедент/уроки BF-S3-P05/S4: полный набор ассетов + SHA256SUMS + cosign; dispatch не верифицируем локально — честный FBP с run-id (не «verified» без прогона).
6. `docs/stage5/STAGE5_SUMMARY.md`: сводка (таблица промптов, verification runs, FBP-лист, параллельность); AGENTS.md §Active Stage → Stage 5 COMPLETE (в том же коммите).

**Артефакты:** `docs/stage5/STAGE5_SUMMARY.md`, Changelog 5.0.0, версии, tag `v5.0.0-stage5`

**КГ:**
- [ ] DoD §4: 100% критериев green или задокументированный FBP
- [ ] Honesty-гейты green (grep: 0 hardcoded; закрытые stubs live; остатки typed)
- [ ] Changelog/версии/tag согласованы (Cargo.toml == Changelog == tag)
- [ ] Release: ассеты полные ИЛИ failure задокументирован с run-id (честный FBP)
- [ ] Коммит `[S5-VER-P02] release: stage5 dod verification + changelog 5.0.0 + tag v5.0.0-stage5`

---

## 3. Жёсткие гейты (dependency gates) — сводка

| # | Гейт | Нарушение = отказ в ревью |
|---|------|---------------------------|
| 1 | Тег `v4.0.0-stage4` (annotated) подтверждён до первого промпта | прецедент precondition Stage 4 |
| 2 | **Amendment-first:** ADR-0037..0042, ADR-0032/0033/0034 (reserved slots), ADR-0029 Am.15/16, ADR-0028 Am.F, ADR-0031 Am.H, SCIP-0003..0006 — отдельным коммитом ДО кодового коммита промпта; регрессия — S5-VER-P01 | BACKLOG §5 «Amendment-first gate», урок BF-S4-P09 (`analytics/retro-stage4.md` §5) |
| 3 | S5-core-P01 → S5-core-P02..P05 (консенсусные промпты требуют SCIP-механизма) | карта §1 |
| 4 | S5-core-P03 → S5-mcp-P01/S5-ui-P01/S5-acp-P02; S5-core-P05 → S5-core-P06; P05+P06 → S5-ui-P02; S5-acp-P01+P03+P06 → S5-acp-P02; S5-ui-P01 → S5-ui-P02 → S5-ui-P03 | карта §1 |
| 5 | S5-VER-P01 после всех; S5-VER-P02 после S5-VER-P01 | прецедент S3-P14→P15, S4-VER-P01→P02 |
| 6 | Тег `v5.0.0-stage5` — только после 100% DoD-критериев §4 | FBP10 |

Параллельность: core P02 ∥ P03 ∥ P04 ∥ P07 (после P01) ∥ acp-P01 (после precondition) ∥ (P07 независим); MCP-трек — после P03 (UserOp-инструменты — после P05/P06); UI-трек — после соответствующих core-бэкендов.

---

## 4. Покрытие DoD Этапа 5 (ROADMAP «Этап 5» + BACKLOG §5)

| Критерий Этапа 5 | Закрывающий промпт(ы) |
|---|---|
| Tail emission работает (test: `block_reward_at_height` correct after `max_supply_pre_tail`) | S5-core-P02 (+ формула Stage 0) |
| EIP-1559 работает (base_fee adjusts; fee invariant holds) | S5-core-P03 (инвариант #20/#31) |
| Threshold encryption mempool работает (txs not visible to miner until inclusion) | S5-core-P04 |
| Account Abstraction работает (paymaster pays gas; social recovery succeeds) | S5-core-P05 + S5-core-P06 |
| Staking infrastructure skeleton (types defined, not active) | S5-core-P07 |
| SCIP process работает (on-chain signaling, activation threshold) | S5-core-P01 |
| Инварианты Stage 0–4 enforced | S5-VER-P01 |
| ADRs Этапа 5 | ADR-0032/0033/0034 (reserved) + ADR-0037..0042 + аменды ADR-0028/0029/0031; SCIP-0003..0006 |
| `Changelog.md` 5.0.0 — economy | S5-VER-P02 |
| BACKLOG §5: paymaster / AA / EIP-1559 / MCP-spec upgrade / ACP relay / multi-node devnet / mobile+a11y / amendment-first | S5-core-P06 / S5-core-P05 / S5-core-P03 / S5-mcp-P02 / S5-acp-P01 / S5-acp-P02 / S5-ui-P03 / гейт #2 + S5-VER-P01 |
| Agent-economy расширение (MCP / A2A / UI — требование постановки) | S5-mcp-P01..P02 / S5-acp-P01..P02 / S5-ui-P01..P03 |

---

## 5. Что НЕ входит в Stage 5 (явно отложено — anti-goals, BACKLOG §5/§6)

| Item | Stage | Причина |
|---|---|---|
| DKG (distributed key generation) для threshold keys | 6+ | v1 — trusted key holder (ROADMAP-митигация риска); DKG — residual S5-VER-P01 |
| Batch auctions / PBS / multidimensional fees (EIP-7706) | 6+ research | ROADMAP: «research, не реализация» |
| PoS/Casper FFG/BLS12-381, staking rewards, slashing activation | 7 | Stage 7; Stage 5 — только типы-скелет (P07) |
| ZK-proofs для ACP escrow (ADR-0035) | 6+ | BACKLOG §5 |
| Go/Java/C++ SDK | 5+ | нет ADR; capacity — после тега, FBP в S5-VER-P02 |
| Полная mobile-реализация | 5+ (после ADR-0033) | Stage 5 — стратегия + bounded spike (S5-ui-P03) |
| TLA+ полное model-checking / внешний аудит | 6 | Stage 6; ACP formal spec → TLA+ — там же |
| State rent / Verkle-замена SMT / receipts prune / Block-STM | SCIP-gated | carry-over BACKLOG §6 |
| SCIP-0001 genesis ceremony, BUG-S1-013/015 ops-gates | mainnet freeze | вне Stage 5 |
| WIT Component Model ABI migration | 5+ | carry-over; JSON ABI остаётся MVP |

---

## 6. Связь с другими документами

- `analytics/ARCHITECT.md` §7 (экономика), §8 (SCIP/governance), §3.5 (mempool), §3.13 (economics), §15 (anti-goals), §17 (PR-чек-лист), §19 (AI Agent orientation) — принципы каждого промпта.
- `analytics/ROADMAP.md` Этап 5 — DoD-источник (§4 этого файла); Этап 6/7 — residuals.
- `analytics/BACKLOG.md` §5/§6 — residual-обязанности; process §7: строки §5 → §4 Done по мере закрытия промптов, «no silent deferral».
- `docs/ADR/` — ADR-0028 (Am.F), ADR-0029 (Am.15/16), ADR-0031 (Am.H), ADR-0032/0033/0034 (reserved), ADR-0037..0042 (new).
- `docs/SCIP/` — SCIP-0001 (exists), SCIP-0003..0006 (new).
- `docs/stage4/STAGE4_SUMMARY.md`, `analytics/retro-stage4.md` §5 (BF-S4-P09) — процесс-уроки: amendment-first, honesty, FBP10.
- `analytics/prompt-stage4.md` — формат-прецедент (контекст-блок §0, гейты §3, DoD-маппинг §4).

---

*План: 16 промптов = 7 core (S5-core-P01..P07) + 2 MCP (S5-mcp-P01..P02) + 2 A2A/ACP (S5-acp-P01..P02) + 3 UI (S5-ui-P01..P03) + 2 verification (S5-VER-P01..P02). Каждый промпт — атомарный коммит с ID. Выполнение — строго по гейтам §3.*
