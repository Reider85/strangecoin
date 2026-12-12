# stage4.md — Промпты Stage 4: Dev-experience + AI agents (MCP, ACP, SDK, JSON-RPC, Modern UI)

**Документ**: `analytics/stage4.md`
**Status**: Draft — готов к выполнению (выполнять строго по порядку гейтов §3)
**Date**: 2026-12-01
**Precondition**: тег `v3.0.0-stage3` (peel `23f4641`, verified — `docs/stage3/TAG_RESOLUTION.md`)
**Источники**: `analytics/ARCHITECT.md` (§15 anti-goals, §17 чек-лист, §19 AI Agent orientation), `analytics/ROADMAP.md` (Этап 4 — Dev-experience + AI agents), `analytics/BACKLOG.md` (§1 open: AI-P05; §2 next up: S4-core-P01..P08; §4 done: AI-P01..AI-P04, UI-P01..UI-P05; §5 residual), `docs/ADR/0028..0031`, `docs/stage3/STAGE3_SUMMARY.md`, `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`, `docs/stage3/THREAT_MODEL_STAGE3.md` (V-43..V-47), `analytics/prompt-stage3.md` §8..§14 (формат-прецедент)

---

## Вводное замечание — что уже сделано в Stage 4 (не дублировать!)

Часть Stage 4 уже закрыта extension-треком `prompt-stage3.md` §8..§14 (статусы — `analytics/BACKLOG.md` §4):

| Prompt | Что сделано | Что осталось (покрывается этим файлом) |
|--------|-------------|----------------------------------------|
| AI-P01 | ADR-0028 (vision + account model), bip32 pin | — |
| AI-P02 | ADR-0029 + `crates/strangecoin-mcp/` (7 tools, 4 resources, stdio + HTTP+SSE, Ed25519-подпись) | hardening → **AI-P07** |
| AI-P03 | ADR-0030 + ACP wire (`0x0E..=0x11`) + escrow-verify + replay-защита + `NoopEscrowVault` | реальный settlement → **AI-P08** |
| AI-P04 | 12 `agent_*` JSON-RPC методов в `crates/strangecoin-api/` (код закоммичен, **сервер не завайнен в узел**, часть данных hardcoded) | live-вайринг → **AI-P06** |
| UI-P01..P05 | ADR-0031 + design system + 5 экранов egui + strangler closeout | **современный web-UI** → S4-ui-P01..P04 |
| AI-P05 | — (queued) | SDK Rust/TS/Python + agent devnet + faucet + 3-agent e2e → **AI-P05** |

Нумерация продолжается: core-трек — `S4-core-P01..P08` (IDs из BACKLOG §2), AI-трек — `AI-P05..AI-P09`, UI-трек — `S4-ui-P01..P04`, residual-трек — `S4-res-P01..P04`, верификация — `S4-VER-P01..P02`. Тег `v4.0.0-stage4` НЕ ставится до закрытия всех треков (FBP10, прецедент S3-P15).

---

## 0. Общий контекст (вставлять в начало каждого промпта)

```
Проект: Strangecoin, Rust, edition 2021, версия 3.0.0 (тег v3.0.0-stage3,
target 23f4641; note BF-S3-P06 — в тег попали extension-коммиты Stage 4).
Структура (после Stage 3 + Stage 4 extension-коммитов):
  Монолит: src/main.rs + src/{lib,consensus,economics,mempool,network,
    blockchain,storage,config,cli,wallet,address,error,events,api,gui}.rs +
    blockchain/{block_executor,chain_selector,state_cache,blockchain_facade,
    consensus_manager}.rs + storage/{mod,codec,migrations}.rs +
    blockchain/read_only.rs (общий read-only VM path для MCP и wallet).
  crates/strangecoin-core (pure, 0 I/O): types, serialize, consensus,
    chain_selector, address, abi/*, state/{inner,sparse_merkle,witness,
    contract_storage}, vm/*, economics/*, governance/scip.rs, escrow
    (calldata codec AI-P03).
  crates/strangecoin-vm-wasm (wasmi =2.0.0, default-on): 13 host fns,
    7 precompiles, JSON ABI, gas metering, receipts/events, sc.value host fn.
  crates/strangecoin-net (feature net, default-on): noise/* (XX handshake,
    ChaCha20-Poly1305, Ed25519 auth), protocol/* (incl. protocol/acp.rs —
    ACP_NEGOTIATE/ACP_TASK/ACP_SETTLE/ACP_REVOKE 0x0E..=0x11, feature acp),
    acp/{handler,nonce} (escrow-verify #24, write-ahead replay #25,
    EscrowSettlement trait + NoopEscrowVault), gossip (erlay/ — stub
    impl_id=0), discovery, peer/*, rate_limiter, sync, sync_engine, shadow/*.
  crates/strangecoin-storage: RocksDB =0.25.0, 7 CF (meta, blocks, state,
    transactions, contract_storage, state_history, mempool), SCHEMA_VERSION=2
    (BF-S3-P02 canonical Account codec), O(1) индексы (txid→(height,index)+raw,
    hash→height, contract→storage_root cache), CachedEngine LRU, pruning
    height-window + archival, snapshot export/import commitment-verified
    (file-based, ADR-0026), write_batch_bench 719.7x.
  crates/strangecoin-mcp (feature mcp, default-on; AI-P02): McpServer
    JSON-RPC dispatch + Ed25519 signing, 7 tools (get_block, get_balance,
    get_nonce, submit_tx, call_contract, estimate_fee, subscribe_events),
    4 resources (chain://tip, chain://block/{h}, chain://tx/{txid},
    chain://contract/{addr}), stdio + Noise-XX-over-HTTP SSE transports,
    impl McpBackend for BlockchainFacade, --mcp-stdio + --mcp-data-dir,
    [mcp] config, fuzz target mcp_determinism, tests/mcp_server.rs (8 green).
  crates/strangecoin-ui (UI-P01..P05): UiBackend/EframeEguiBackend,
    design system (7×11 shades, spacing, typography, radius, shadow tokens),
    14 компонентов light/dark, screens/{wallet,dashboard,tx_detail,
    agent_activity,settings}, StranglerLauncher + GuiApp (legacy WalletApp
    удалён), i18n 254 ключа × en/ru/zh (fluent), accessibility.rs (WCAG AA
    gate) + focus.rs, insta snapshots, [ui] theme/locale config.
  crates/strangecoin-api (AI-P04): 12 agent_* методов (agent_getSession,
    agent_signAndSubmitBatch, agent_sponsorTx, agent_estimateTaskCost,
    agent_getActivity и др.), session/challenge auth, permission matrix,
    batch codec + BatchExecutor example. ВАЖНО (honesty, AI-P04): сервер
    НЕ завайнен в узел, agent_getActivity и ряд методов возвращают
    hardcoded данные; UI-P05 адаптеры их не потребляют как live-telemetry.
  Workspace: members = [".", "crates/strangecoin-core", "crates/
    strangecoin-vm-wasm", "crates/strangecoin-net", "crates/
    strangecoin-storage", "crates/strangecoin-mcp", "crates/
    strangecoin-ui", "crates/strangecoin-api"].
  Тесты: 101 suite / 912 passed база Stage 3 + mcp/acp/ui-наборы; fuzz/
    fuzz_targets/ (9 + mcp_determinism + acp_handler).
  Теги: v1.1.0-stage1, v1.5.0-stage1.5, v2.0.0-stage2, v3.0.0-stage3
    (annotated; авторитетный target — origin 23f4641).
Известные прорехи (Stage 4 scope — закрываются промптами этого файла):
  - JSON-RPC eth_* отсутствует; crates/strangecoin-api не подключён к узлу.
  - HD wallet (BIP-39/44) отсутствует; SLIP-44 coin_type не зарегистрирован.
  - SDK cargo-strangecoin / strangecoin-sdk отсутствует (AI-P05 открыт).
  - Devnet, faucet, explorer, indexer отсутствуют; agent_getActivity —
    hardcoded (S4-core-P07 indexer закроет).
  - Metrics (Prometheus/OpenTelemetry), Docker/systemd — отсутствуют.
  - MCP: pagination/size caps отсутствуют; subscribe_events не привязан к
    EventBus-уведомлениям; mcp-cli round-trip — env-gated (не CI).
  - EscrowSettlement = NoopEscrowVault: ACP_SETTLE не завершает on-chain
    путь; ACP lifecycle без персистентной state machine (только nonce).
  - Wire snapshot sync (GET_SNAPSHOT P2P) отсутствует (S3-P13 file-based);
    witness по wire не релеится (S3-P11 node-API only); decoder fuzz
    target отсутствует; VM stateless-путь (вариант A) не реализован
    (BF-S3-P03 fail-closed typed reject, WITNESS_FORMAT_VERSION=1).
  - Wallet не вынесен в крейт (ARCHITECT §10.5); rusty-leveldb — dev-dep
    (окно миграции не закрыто).
Принципы:
  - 1 промпт = 1 атомарный коммит, ID промпта в сообщении, формат:
    «[S4-core-PNN | AI-PNN | S4-ui-PNN | S4-res-PNN | S4-VER-PNN] <area>:
    <short description>».
  - ADR пишется ДО кода. Stage 4 новые ADR: ADR-0036 (web UI stack — до
    S4-ui-P01); аменды: ADR-0030 Amendment (real settlement — до AI-P08),
    ADR-0026 Amendment (wire transport — до S4-res-P01), ADR-0024 Amendment
    (witness v2 — до S4-res-P03). Нумерация ADR: если 0036 занят
    a11y-migration ADR (BACKLOG §5), применяется renumbering-прецедент
    Stage 2/3 (фиксируется в коммите).
  - Любое изменение консенсусных правил — через SCIP + activation height.
    Mainnet НЕ запущен; regtest/devnet — прямые правки допустимы до тега
    v4.0.0-stage4, каждая фиксируется в Changelog 4.0.0 (breaking —
    помечать явно, прецедент Changelog 3.0.0).
  - Валидация на входе (размеры, подписи, время, генезис, replay, rate,
    gas) не ослабляется НИ одним промптом (DoD: инварианты 26/26 Stage 0-3,
    regression S4-VER-P01).
  - Determinism (V-21): tool/RPC outputs — pure functions от chain state,
    без wall clock/RNG/network jitter; триггеры — по block height;
    кодировки — sorted/canonical. Ревью на детерминизм — обязательный
    пункт КГ.
  - Pure core 0 I/O сохраняется (CI source-gates); новые подсистемы —
    strangler-крейты, монолит остаётся оркестратором.
  - Pin policy Stage 4: eframe/egui =0.22.0, fluent, wasmi =2.0.0,
    rocksdb =0.25.0, bip32 (версия зафиксирована AI-P01), MCP spec
    2024-11-05 (ADR-0029); обновления — только через SCIP после mainnet
    freeze.
  - Honesty rule (прецедент AI-P04/UI-P05): ни один RPC-метод, tool или
    UI-элемент не должен притворяться живым, если он stub — явная пометка
    в ответе/UI и в ADR-аменде; hardcoded данные запрещены.
  - После каждого промпта: cargo check и cargo test --workspace green;
    clippy -D warnings green. Windows host preamble (PATH
    C:\msys64\mingw64\bin) обязателен перед cargo; root-чанки с -j 2
    (parallel-link gotcha, прецедент S3-P08/S3-P15).
  - Логирование — только tracing; println! запрещён. Секреты — только в
    keystore (AES-256-GCM + PBKDF2) / env; в config не писать.
  - Запрещено обновлять Changelog/README/AGENTS.md о работе, для которой
    ещё нет коммита с файлами (урок retro §8.1, FBP10).
Сокращения: КГ — критерии готовности; FBP — зафиксированное отклонение
  от literal-спеки; DoD — Definition of Done.
```

---

## 1. Карта зависимостей промптов

```
Precondition: тег v3.0.0-stage3 verified
                          │
   ┌──────────────────────┼──────────────────────────────┐
   │ CORE TRACK           │ AI TRACK                     │ RESIDUAL TRACK
   │                      │                              │
   │ S4-core-P01 (API) ───┼──→ AI-P06 (live agent_*)     │ S4-res-P01 (wire snapshot)
   │   │   │              │      ↑ (нужен S4-core-P07    │ S4-res-P02 (wire witness+fuzz)
   │   │   │              │        для getActivity live) │ S4-res-P03 (witness v2/VM)
   │   │   └→ S4-core-P05 │                              │ S4-res-P04 (wallet crate+ops)
   │   │      (explorer   │ AI-P07 (MCP hardening)       │   (независимы; после
   │   │       backend)   │ AI-P08 (real EscrowVault)    │    precondition, ∥ core)
   │   │      ↓ S4-ui-P01 │ AI-P09 (ACP SDK bindings)    │
   │   │                  │  (после AI-P07/P08           │
   │   └→ S4-core-P03     │   желательны, не гейт)       │
   │      (cargo-sc)      │                              │
   │                      │                              │
   │ S4-core-P02 (HD) ──→ S4-core-P04 (devnet) ──→ S4-core-P06 (faucet)
   │   │                        │                       │
   │   │                        └──────→ AI-P05 (SDK + agent devnet + 3-agent e2e)
   │   │                                 ↑ (нужны S4-core-P01/P02/P04,
   │   │                                   AI-P07, AI-P08)
   │   └──────────→ S4-core-P08 (metrics, независим)
   │
   │ S4-core-P01 + S4-core-P07 ──→ S4-core-P05 (explorer backend)
   │ S4-core-P07 ──→ AI-P06 (getActivity live), S4-ui-P02 (agent console)
   │ S4-core-P05 ──→ S4-ui-P01 (explorer SPA)
   │ S4-core-P06 ──→ S4-ui-P03 (faucet + docs web)
   │ S4-ui-P01 ──→ S4-ui-P02, S4-ui-P03 (общий web stack)
   │ S4-ui-P01..P03 ──→ S4-ui-P04 (токены/a11y унификация, финал UI-трека)
   │
   └── ВСЕ треки закрыты ──→ S4-VER-P01 (инварианты+threat model)
                             ──→ S4-VER-P02 (DoD + Changelog 4.0.0 + tag v4.0.0-stage4)
```

Жёсткие гейты (§3):

1. **Tag gate**: ни один промпт не начинается до подтверждения тега `v3.0.0-stage3` (origin, peel `23f4641`).
2. **ADR до кода**: S4-ui-P01 не без ADR-0036; AI-P08 не без аменды ADR-0030; S4-res-P01 не без аменды ADR-0026; S4-res-P03 не без аменды ADR-0024.
3. **API до потребителей**: S4-core-P01 до AI-P06, S4-core-P03, S4-core-P05; S4-core-P07 до AI-P06 и S4-ui-P02; S4-core-P02 до S4-core-P04; S4-core-P04 до S4-core-P06 и AI-P05.
4. **AI-P08 до AI-P05** (SDK-кнуты ACP-helper'ов требуют завершённого settlement-цикла; иначе SDK документирует stub — запрещено honesty rule).
5. **Verification строго последним**: S4-VER-P01 после всех, S4-VER-P02 после S4-VER-P01.

---

## 2. Список промптов

### S4-core-P01. `crates/strangecoin-api/`: JSON-RPC 2.0 сервер (eth_* + sc_*) + wiring в узел

**Цель:** production JSON-RPC 2.0 сервер, завайненный в узел, с `eth_*`-совместимой поверхностью (MetaMask/WalletConnect interop) и Strangecoin-специфичными `sc_*`-методами. Это фундамент для AI-P06 (agent_* live), S4-core-P03 (SDK), S4-core-P05 (explorer backend).

**Контекст:** ROADMAP Этап 4 требует `crates/strangecoin-api/` с eth_* методами, WS-подписками и CLI. Крейт уже существует (AI-P04) с 12 `agent_*`-методами, но сервер не запускается из `src/main.rs`. Consensus-граница: API — read-мост над `BlockchainFacade` + relay подписанных tx в mempool; никаких консенсусных решений в API-слое. Determinism #23: outputs — pure functions от chain state.

**Задачи:**

1. Спроектировать транспорт: HTTP (POST, JSON-RPC 2.0, batch) + WebSocket (subscriptions). Crates: `jsonrpsee` ИЛИ `axum` + hand-rolled dispatch (выбор зафиксировать в коммите; pin `=`). API-слой НЕ входит в core-крейт (0 I/O сохраняется) — живёт в `crates/strangecoin-api` + тонкий wiring в `src/main.rs`.
2. Методы (read): `eth_chainId`, `eth_blockNumber`, `eth_getBalance`, `eth_getTransactionCount` (nonce), `eth_getBlockByNumber/ByHash`, `eth_getTransactionByHash`, `eth_getTransactionReceipt`, `eth_call` (read-only VM через `src/blockchain/read_only.rs`), `eth_getLogs` (фильтр по address/topics через индексы S3-P09), `eth_gasPrice` (фиксированный — Stage 5 fee market, честная пометка).
3. Методы (write): `eth_sendRawTransaction` (только raw signed tx — без keys в узле), `eth_sendTransaction` → honest error `SigningNotSupported` (узел не хранит ключи; указать на SDK/CLI).
4. Strangecoin-специфика: `sc_getTip`, `sc_getValidatorSet` (PoW-фаза: честный ответ «PoS не активен, Stage 7» или пустой сет с флагом), `sc_getMempool` (content через mempool CF), `sc_getWitness` (witness блока через `build_witness_for_block`).
5. `eth_subscribe`/`eth_unsubscribe` (WS): `newHeads`, `logs`, `pendingTransactions` — через EventBus (Stage 1), fold-дельты, без blocking consensus.
6. Config `[rpc]`: `http_port` (default 8545), `ws_port` (8546), `enabled` (default false — явный opt-in), `max_connections`, `request_timeout_ms`; rate limit — reuse Stage 2 token-bucket.
7. Wiring: `src/main.rs` запускает RPC-сервер как tokio-task (headless-режим), graceful shutdown (сценарий §4.7), health-лог.
8. Тесты: `tests/rpc_eth_read.rs` (golden-ответы, determinism — повторный вызов = байт-в-байт), `tests/rpc_send_raw.rs` (валидная/невалидная подпись, replay, mempool-путь), `tests/rpc_subscribe.rs` (WS: майн блока → событие), `tests/rpc_rate_limit.rs`. Fuzz: JSON-RPC decoder.
9. Обновить `docs/spec/` — `rpc_api.md` (методы, ошибки, лимиты).

**Артефакты:**
- `crates/strangecoin-api/src/{server,eth,sc,ws,rate_limit}.rs`
- wiring `src/main.rs` + `[rpc]` config
- `tests/rpc_*.rs`, fuzz target, `docs/spec/rpc_api.md`

**КГ:**
- [ ] Сервер завайнен в узел: `cargo run --release -- --headless` + `curl` → `eth_blockNumber` отвечает реальным tip
- [ ] Все eth_* read-методы green на живой цепочке; eth_call использует read-only VM path
- [ ] `eth_sendRawTransaction` валидирует подпись/nonce/gas fail-closed, инвалиды отклоняются типизированными ошибками
- [ ] WS-subscriptions работают через EventBus, без polling
- [ ] Determinism: read-ответы byte-identical при повторе (тест)
- [ ] Rate limit + max_connections enforced (тест)
- [ ] `cargo test --workspace` green, clippy -D warnings green
- [ ] Коммит `[S4-core-P01] api: JSON-RPC 2.0 server (eth_* + sc_*) + node wiring`

---

### S4-core-P02. HD Wallet (BIP-39/44) + SLIP-44 coin_type + CLI wallet-команды + Ledger (feature)

**Цель:** детерминированная HD-деривация ключей агентов и операторов (agent identity = wallet identity, ADR-0028 §19.1), интеграция с keystore и CLI.

**Контекст:** bip32-версия запинена решением AI-P01. Keystore уже есть (AES-256-GCM + PBKDF2, `src/wallet/`). SLIP-44 требует registration request — coin_type пока `1234'` (временный, зафиксирован в ADR-0028; registration — ops-задача вне кода, пометить в ADR-аменде). Hardware wallet — feature-gated (не блокирует трек).

**Задачи:**

1. Мнемоника BIP-39: генерация (12/24 слов, энтропия из OS RNG — НЕ детерминированная, это ключи), checksum-валидация, ru/en wordlists (bip39 crate, pin `=`).
2. Деривация BIP-44: `m/44'/1234'/account'/change/address_index`; sub-agents: `m/44'/1234'/<agent_id>'` (ADR-0028); deriving-only-from-xpub (watch-only) поддержка.
3. Крейт/модуль: `crates/strangecoin-wallet/` scaffolding (strangler §10.5 — полный перенос `src/wallet/` в S4-res-P04; здесь — только HD-слой, чтобы не раздувать промпт) ИЛИ `src/wallet/hd.rs` (выбор зафиксировать; предпочтителен крейт-старт — прецедент strangecoin-storage S3-P04).
4. Keystore-интеграция: импорт мнемоники → шифрованный keystore (существующий AES-GCM/PBKDF2 путь), экспорт xpub, rotating session keys (ADR-0028 §19.1.1).
5. CLI: `--balance <addr>`, `--send --sign <tx>` (offline-sign → `eth_sendRawTransaction`/P2P), `--mine-once`, `--change-password`, `wallet new|import|export-xpub|derive <path>`.
6. Ledger: feature `ledger`, транспорт через `ledger-transport` (HID), подпись APDU-path; без железа — CI-тесты на mock-транспорте, честная пометка в README.
7. SLIP-44: файл `docs/SLIP44-registration.md` (draft заявки) + ADR-0028 Amendment A (coin_type 1234' → финальный номер при регистрации).
8. Тесты: golden-векторы BIP-39/44 (известные мнемоники), deriv-path proptest, keystore round-trip, CLI e2e (regtest).

**Артефакты:**
- `crates/strangecoin-wallet/` (или `src/wallet/hd.rs`), CLI-команды, `docs/SLIP44-registration.md`, ADR-0028 Amendment A

**КГ:**
- [x] Golden-векторы BIP-39/44 совпадают с reference (Trezor vectors)
- [x] Derivation path `m/44'/1234'/...` и agent-path задокументированы в ADR-0028 аменде
- [x] Мнемоника НИКОГДА не попадает в config/лог/tracing (тест + code review)
- [x] Keystore round-trip: import → encrypt → restart → sign работает
- [x] CLI `--send --sign` produce валидную tx, принимаемую `eth_sendRawTransaction` (S4-core-P01) — e2e тест
- [x] Ledger — feature-gated, mock-транспорт green в CI
- [ ] Коммит `[S4-core-P02] wallet: HD BIP-39/44 + SLIP-44 draft + CLI wallet commands + ledger feature`

---

### S4-core-P03. `cargo-strangecoin` SDK (foundry-аналог) + `crates/strangecoin-sdk/` core lib

**Цель:** developer tooling: scaffold/test/deploy/verify/fuzz контрактов одной командой, поверх JSON-RPC (S4-core-P01).

**Контекст:** ROADMAP Этап 4: `cargo strangecoin new|test|deploy|verify|fuzz`. `crates/strangecoin-sdk/` — Rust core lib (wallet ops, sign, submit, RPC client), на которой позже строятся TS/Python-байндинги AI-P05. Контрактный путь: Rust → wasm32-unknown-unknown → wasmi (Stage 1.5 ABI, JSON ABI).

**Задачи:**

1. `crates/strangecoin-sdk/`: `RpcClient` (HTTP+WS поверх S4-core-P01), `Wallet` (обёртка над HD S4-core-P02: derive/sign/offline), `ContractFactory` (deploy/encode ABI), `Signer` trait (мыс: local keystore / Ledger / in-memory test).
2. `crates/strangecoin-cli/` (или `src/bin/cargo-strangecoin.rs`): subcommands — `new <name>` (шаблон контракта: Cargo.toml + rust-toolchain + тест-каркас + ABI-макросы), `test` (спавнит in-process regtest VM — без ноды; foundry-стиль), `deploy <network>` (network = devnet/testnet URL из config), `verify <address>` (сверка on-chain code hash ↔ локальный build, отчёт), `fuzz <target>` (обёртка cargo-fuzz для контрактных host-fn границ).
3. `cargo strangecoin test` — in-process devnet-mini: tempdir RocksDB + instant-mining, deterministic seed — окружение из S4-core-P04 reusable-lib (если P04 ещё не закрыт — вынести общий `devnet_core` в этом промпте, координация через гейт §3: P03 зависит от P01, но НЕ от P04; зафиксировать FBP если порядок изменится).
4. ABI-тулинг: генерация JSON ABI из rust-макросов (Stage 1.5 формат), codegen для Rust-клиента контракта.
5. Тесты: e2e new→test→deploy→verify на devnet; sign→sendRaw через SDK; verify ловит подменённый bytecode.

**Артефакты:**
- `crates/strangecoin-sdk/`, `crates/strangecoin-cli/` (cargo-strangecoin), шаблоны `templates/contract/`, `examples/sdk_*`

**КГ:**
- [ ] `cargo strangecoin new foo && cargo strangecoin test` → green без запущенной ноды
- [ ] `deploy` → `verify` round-trip на devnet green; verify отклоняет mismatch
- [ ] SDK `RpcClient` покрывает все read-методы S4-core-P01 + WS-подписки
- [ ] Signer trait: in-memory signer в тестах, keystore в CLI
- [ ] Документация `docs/spec/sdk.md` (краткая, полная — docs-website S4-ui-P03)
- [ ] Коммит `[S4-core-P03] sdk: cargo-strangecoin (new/test/deploy/verify/fuzz) + strangecoin-sdk core lib`

---

### S4-core-P04. Local devnet (anvil-аналог) + instant mining + time-travel

**Цель:** одно-командный локальный сеть-стенд для разработки контрактов и агентских сценариев.

**Контекст:** ROADMAP Этап 4: `sc devnet start`, 10 pre-funded × 1000 SC, `sc devnet mine 100`, `sc devnet fork`. Determinism: instant mining — height-based (тик по команде, не по времени); pre-funded ключи — ДЕТАЕРМИНИРОВАННЫЕ тестовые мнемоники (hardcoded dev-mnemonic, помечены «DEVNET ONLY — не использовать вне regtest», иначе избежать опасной практики нельзя, но scope-ограничить chain_id регтеста).

**Задачи:**

1. `sc devnet start`: regtest genesis (chain_id devnet), instant-mining mode (блок по RPC `sc_devnetMine` или автопо-транзакции), pre-funded 10 аккаунтов × 1000 SC из dev-mnemonic (S4-core-P02 derive path).
2. Time-travel: `sc devnet mine 100` — мгновенный майн N блоков (пустых/с mempool), difficulty retarget отключён/зафиксирован на regtest (consensus-параметр genesis, не SCIP — mainnet не затронут).
3. `sc devnet fork <snapshot>`: старт от snapshot-файла S3-P13 (import path) — «fork mainnet» реализуется как fork от свежего testnet snapshot (honest naming: `--fork-from-snapshot <file>`; реальный mainnet отсутствует).
4. `tools/devnet/`: runbook, docker-compose (в связке с S4-res-P04 ops), примеры curl.
5. Reusable-lib: `devnet_core` для `cargo strangecoin test` (S4-core-P03) и agent devnet (AI-P05).
6. Тесты: e2e — старт, префанды видны через `eth_getBalance`, mine 100 → height+100, fork-from-snapshot восстанавливает state root (commitment verify reuse).

**Артефакты:**
- `src/cli/devnet.rs` + `devnet_core` lib + `tools/devnet/` + тесты

**КГ:**
- [ ] `sc devnet start` → 10 аккаунтов с 1000 SC (проверено RPC)
- [ ] `sc devnet mine 100` — детерминирован: повторный прогон = идентичные блоки (кроме timestamp-полей — зафиксировать политику: regtest timestamp = height × fixed_delta)
- [ ] Fork-from-snapshot: state root совпадает с экспортированным
- [ ] dev-mnemonic помечен и изолирован chain_id (тест: devnet-tx отвергается testnet-config-узлом)
- [ ] Коммит `[S4-core-P04] devnet: anvil-analog local devnet + instant mining + fork-from-snapshot`

---

### S4-core-P05. Block explorer backend (web-based, read API + events)

**Цель:** backend эксплорера: поисковый read-API поверх indexer'а и ноды, готовый к потреблению SPA (S4-ui-P01).

**Контекст:** ROADMAP Этап 4: «Web UI для просмотра блоков/транзакций/адресов/контрактов». Разделение: backend (этот промпт) — read-only REST/JSON-RPC над `strangecoin-api` + indexer (S4-core-P07); frontend — S4-ui-P01. Если S4-core-P07 ещё не закрыт — backend деградирует к прямым node-запросам (O(1) индексы S3-P09 достаточны для блоков/tx; event-фильтры — через `eth_getLogs`), FBP фиксируется.

**Задачи:**

1. `tools/explorer/backend/` (или extension `crates/strangecoin-api` feature `explorer`): REST endpoints `/api/v1/{blocks,txs,addresses,contracts,events,search}` + pagination (height-курсоры, детерминированный порядок).
2. Search: by address/txid/block height/hash — через индексы txid→(height,index), hash→height (S3-P09); contract source-verification статус из S4-core-P03 verify-данных (если доступны).
3. Contract view: ABI (JSON Stage 1.5), storage-root, read-only `eth_call` прокси.
4. Event logs viewer API: filter by contract/topic/block-range, через логи-индекс indexer'а (S4-core-P07) при наличии.
5. Rate limit + CORS-политика + кэш-заголовки; read-only (никаких write-прокси).
6. Тесты: pagination determinism, search golden-векторы, rate limit.

**Артефакты:**
- `tools/explorer/backend/` (+ OpenAPI spec `docs/spec/explorer_api.yaml`)

**КГ:**
- [ ] Search по txid/address/height отвечает O(1)-быстро (индексы), golden-тесты green
- [ ] Pagination детерминирована (повторный запрос = идентичный ответ)
- [ ] Read-only: write-методы отсутствуют (code-review + тест на 405)
- [ ] OpenAPI spec синхронизирован с реализацией (CI-чек)
- [ ] Коммит `[S4-core-P05] explorer: read-only backend API + search + events`

---

### S4-core-P06. Testnet faucet (service + rate limit + captcha)

**Цель:** раздача testnet-токенов разработчикам и агентам (AI-агенты — первоклассные получатели: faucet funds agent wallets, ADR-0028).

**Контекст:** ROADMAP Этап 4: web UI запроса, rate limit 1 req/IP/day, captcha. Faucet — ТОЛЬКО testnet/devnet (chain_id check fail-closed). Backend может быть без UI (UI — S4-ui-P03), но API + CLI-режим — здесь.

**Задачи:**

1. `tools/faucet/`: сервис (tokio) с hot-wallet (keystore, отдельная mnemonic, лимит баланса — automatic stop при < X SC, alert tracing).
2. Rate limit: 1 request/IP/day (persistent store — RocksDB или sqlite, deterministic reset по UTC-date — допустить wall-clock ТОЛЬКО в ops-сервисе, не в консенсусе; зафиксировать в комментарии), плюс per-адрес лимит.
3. Captcha: server-side проверка (hCaptcha/Turnstile token, конфиг-ключ; в dev-режиме — отключаемо честным флагом `captcha_required=false`).
4. Agent mode: `faucet fund-agent --count N` — fund N HD-агентов (используется AI-P05 devnet).
5. API: POST `/fund {address, captcha_token}` → txid; GET `/status` (баланс, дневной лимит).
6. Тесты: rate limit (вторая попытка отклонена), chain_id mismatch отклонён, empty-wallet fail-closed.

**Артефакты:**
- `tools/faucet/` + конфиг + тесты + `docs/spec/faucet.md`

**КГ:**
- [ ] 1 req/IP/day enforced (тест), per-адрес лимит enforced
- [ ] chain_id fail-closed: faucet не работает на mainnet-config
- [ ] Hot-wallet баланс-лимит + alert
- [ ] `fund-agent` mode совместим с AI-P05
- [ ] Коммит `[S4-core-P06] faucet: testnet faucet service + rate limit + captcha + agent mode`

---

### S4-core-P07. Indexer (`crates/strangecoin-indexer/`) + GraphQL + agent-activity indexing

**Цель:** индексация цепи и АГЕНТСКОЙ активности (ACP-сообщения, batched txs, sponsor txs) для `agent_getActivity` и эксплорера/консоли.

**Контекст:** ROADMAP Этап 4: Subgraph/sqd-аналог. Критично для AI-позиционирования (ARCHITECT §19.1.1: «регистрация — off-chain (indexer, MCP agent_* методы)»). Закрывает honesty-debt AI-P04: `agent_getActivity` сейчас hardcoded. Storage: подписка на новые блоки через EventBus (не polling wall-clock), складывание в собственные индексные таблицы (RocksDB отдельный CF-set ИЛИ отдельная DB — зафиксировать в аменде ADR-0024/0028).

**Задачи:**

1. `crates/strangecoin-indexer/`: подписчик EventBus → нормализованные записи (blocks, txs, contract_events, agent_activity).
2. Agent-activity recognition: batched tx (одна подпись N вызовов — паттерн Stage 1.5 contract), ACP-сообщения (экспорт из net-handler: negotiations/tasks/settlements с txid escrow-ссылками), sponsor-транзакции (пока stub-маркер), faucet-фанды.
3. GraphQL API (async-graphql, pin): queries blocks/txs/events/agentActivity (filter by agent_id, counterparty, time-ОК-НО детерминированный height-range ordering), subscriptions (WS).
4. Custom subgraphs: декларативный mapping (TOML: contract address → event → entity transform) — минимальный interpreter, без произвольного кода (safety).
5. Reorg-обработка: rollback по common-ancestor (reuse Phase A/B паттерна S3-P09), idempotent reindex.
6. `agent_getActivity` data-source: метод в `crates/strangecoin-api` переключается с hardcoded на indexer-клиент (с配合 AI-P06, гейт §3).
7. Тесты: reorg-rollback, idempotent reindex, agent-activity golden (ACP-сессия → записи), GraphQL snapshot.

**Артефакты:**
- `crates/strangecoin-indexer/` + GraphQL schema + `docs/spec/indexer.md` + аменда ADR-0024 (indexer CF-set)

**КГ:**
- [ ] EventBus-driven: indexer не опрашивает wall-clock; height-based прогрессия
- [ ] Reorg: rollback + reindex green (тест с форком цепи)
- [ ] agentActivity возвращает РЕАЛЬНЫЕ ACP/batched события (integration-тест с 2 агентами)
- [ ] GraphQL schema опубликована, snapshot-тесты green
- [ ] Коммит `[S4-core-P07] indexer: crate + GraphQL + agent activity indexing + reorg rollback`

---

### S4-core-P08. Metrics (Prometheus) + OpenTelemetry tracing

**Цель:** наблюдаемость ноды для операторов и agent-infra.

**Контекст:** ROADMAP Этап 4: prometheus exporter, OpenTelemetry. Anti-goal `println!` — metrics это не logging; endpoint read-only.

**Задачи:**

1. `prometheus` exporter: `/metrics` (config `[metrics] port/enabled`, default off). Метрики: peers (connected/banned/score-distro), mempool size/evictions, block time (height-based deltas), sync status, chain tip lag, storage (CF sizes, cache hit-rate), VM gas usage, RPC/MCP/ACP request counters+latency histograms, faucet/indexer health.
2. OpenTelemetry: tracing-opentelemetry bridge (opt-in), span-корреляция block-executor/sync/ACP-handler.
3. Дашборд-заготовка: `tools/metrics/dashboard.json` (Grafana JSON, без сервиса).
4. Тесты: endpoint green, counters инкрементируются при событиях, no wall-clock в consensus-путях (metrics — наблюдение, не поведение).

**Артефакты:**
- metrics-модуль + `[metrics]` config + `tools/metrics/dashboard.json`

**КГ:**
- [ ] `/metrics` отдаёт перечисленный набор, counters растут при активности (тест)
- [ ] default off; enabled-режим не влияет на консенсус/детерминизм
- [ ] clippy/test green
- [ ] Коммит `[S4-core-P08] metrics: prometheus exporter + OpenTelemetry bridge + grafana dashboard`

---

### AI-P05. Agent SDK (Rust + TS + Python) + agent devnet + faucet + 3-agent e2e

**Цель:** финализировать AI-P05 из BACKLOG §1: мультиязычный SDK для ИИ-агентов + one-command agent devnet + сквозной 3-агентный сценарий.

**Контекст:** последняя очередь-extension Stage 3, перенесённая сюда. Зависимости теперь доступны: S4-core-P01 (RPC), S4-core-P02 (HD), S4-core-P04 (devnet), S4-core-P06 (faucet agent mode), AI-P07 (MCP client helpers), AI-P08 (ACP helpers — гейт §3 #4). Target-фреймворки: LangChain, AutoGen, CrewAI (Python), MCP-клиенты (Claude/GPT/mcp-cli).

**Задачи:**

1. Rust SDK (`crates/strangecoin-sdk/`, extends S4-core-P03): `AgentWallet` (HD sub-agent path, rotating session keys), `McpClient` (stdio/HTTP+SSE, вызовы 7 tools + resources), `AcpClient` (negotiate/task/settle/revoke поверх net API ИЛИ через узел-RPC — выбрать и задокументировать).
2. TypeScript SDK: генерация типов из Rust через `ts-rs` (или wasm-bindgen — выбрать, зафиксировать в ADR-0028 Amendment B); тонкий runtime (RPC + MCP HTTP client); npm-пакет layout в `sdk/typescript/`.
3. Python SDK: `sdk/python/` (pyo3-обёртка над Rust core ИЛИ чистый Python поверх RPC — выбрать по критерию «работает в LangChain/AutoGen/CrewAI без Rust toolchain» → предпочтителен чистый Python с Rust-пином для криптографии через `strangecoin-sdk` FFI opt-in).
4. Agent devnet: `cargo strangecoin agent devnet` — поднимает N нод + faucet-фандинг N agent-кошельков + bootstrap ACP-пиров (tools/devnet/agent/).
5. Cookbook `examples/agent_*`: (a) single-agent on-chain read через MCP, (b) multi-agent ACP task settlement (negotiate→task→settle on-chain escrow — требует AI-P08), (c) sponsored tx — ЧЕСТНО помечен stub (Stage 5 paymaster, ADR-0032), пример показывает batched tx вместо sponsor.
6. 3-agent e2e: `tests/agents_three_party.rs` — 3 агента, ACP task chain (A нанимает B, B субподряд C), on-chain settle обоих эскроу, verifier-проверка final state.
7. LangChain/AutoGen/CrewAI-интеграции: минимальные tool-wrapper'ы в python SDK (+ примеры), без глубокой интеграции в фреймворки (honest scope).

**Артефакты:**
- `sdk/typescript/`, `sdk/python/`, `crates/strangecoin-sdk` extensions, `tools/devnet/agent/`, `examples/agent_*`, `tests/agents_three_party.rs`, ADR-0028 Amendment B

**КГ:**
- [ ] 3-agent e2e green: полный ACP-цикл с on-chain settlement двух эскроу
- [ ] TS и Python SDK: установлены из пакета, примеры (a)/(b) green без Rust toolchain
- [ ] MCP client в SDK проходит round-trip с `crates/strangecoin-mcp` (и с mcp-cli env-тестом)
- [ ] Sponsored tx пример честно помечен stub; batched tx работает
- [x] agent devnet: одна команда → N нод + фанды + ACP-bootstrap (FBP: single-node
  in-process chain + N agent identities; multi-node P2P перенесено в Stage 5+ —
  BACKLOG §5, строка "Multi-node P2P agent devnet in CLI", ADR-0028 Amendment F)
- [ ] Коммит `[AI-P05] sdk: agent SDK (Rust/TS/Python) + agent devnet + 3-agent ACP e2e`

---

### AI-P06. Live-вайринг `agent_*` JSON-RPC в узел (honesty closeout AI-P04)

**Цель:** перевести 12 `agent_*`-методов из dead-code в живой RPC-сервис: session auth поверх реальной цепи, batch-подпись с HD-ключами, `agent_getActivity` из indexer'а — убрать hardcoded данные.

**Контекст:** AI-P04 honesty-заметка (BACKLOG §4): «код закоммичен; сервер не завайнен в узел; `agent_getActivity` возвращает захардкоженные данные». Honesty rule — обязательный принцип этого стейджа. Гейты: S4-core-P01 (RPC-инфраструктура), S4-core-P07 (indexer data source), S4-core-P02 (ключи).

**Задачи:**

1. Вайринг: `crates/strangecoin-api` agent-модуль подключается к серверу S4-core-P01 (единый dispatch, permission matrix сохраняется), `[rpc] agent_enabled` config.
2. `agent_getSession`: session/challenge auth на живых ключах (challenge → подпись agent-key → session_id; TTL height-based — determinism, не wall-clock; persist в RocksDB meta CF).
3. `agent_signAndSubmitBatch`: подпись N tx через подключённый signer (keystore/session key) — или honest error если узел без ключей (node не обязан хранить ключи: поддержать оба режима, режим определяется config).
4. `agent_estimateTaskCost`: реальный gas-estimate (read-only VM dry-run) + ACP escrow cost-формула из ADR-0030 (фикс. fees — честная пометка Stage 5).
5. `agent_getActivity`: live из indexer (S4-core-P07); degraded-режим «indexer unavailable» — явный typed error, НИКАКИХ заглушек-данных.
6. `agent_sponsorTx`: остаётся typed stub `NotImplementedUntilStage5` (ADR-0032 paymaster) — уже честно; проверить что UI-P05-строки показывают stub-статус.
7. Удалить все hardcoded ветки; тест `tests/agent_rpc.rs` переписать на live-путь; добавить e2e: MCP-клиент-агент → session → batch → mempool → блок → indexer → getActivity.

**Артефакты:**
- wiring + удаление hardcoded + `tests/agent_rpc.rs` live + ADR-0028 Amendment C (live semantics)

**КГ:**
- [ ] Ни одного hardcoded-возврата в agent_* (grep-гейт в CI: `agent_getActivity` не содержит литеральных fixture-данных вне тестов)
- [ ] Session TTL — height-based (тест подменой высоты)
- [ ] e2e: session → batch → block → indexer → getActivity green
- [ ] `agent_sponsorTx` — typed stub с ссылкой на Stage 5
- [ ] Коммит `[AI-P06] api: live agent_* wiring (session auth, batch signing, indexer-backed activity)`

---

### AI-P07. MCP hardening: детерминизм, подпись, auth, pagination, EventBus-subscriptions

**Цель:** довести `crates/strangecoin-mcp` (AI-P02) до production: закрыть V-43/V-44 mitigation-хвосты, привязать `subscribe_events` к EventBus, добавить pagination/size caps, поднять mcp-cli round-trip в CI.

**Контекст:** ADR-0029 требует: output determinism (#23), подпись ответов node_id Ed25519 (V-43), rate limit (V-44). Фактически AI-P02 дал подпись и базовый dispatch; отсутствуют pagination (большие resources), subscribe_events как живые notifications, CI-интеграция mcp-cli, авторазмер-caps. MCP spec pin 2024-11-05 (ADR-0029).

**Задачи:**

1. Determinism-аудит: все tool outputs — pure functions от chain state; `chain://tip` и block-ресурсы не содержат wall-clock полей; тест byte-identical repeat (расширение fuzz `mcp_determinism`).
2. Pagination: `chain://block/{h}` list-ресурсы и `subscribe_events` history — cursor-based (height-курсор), max page size config `[mcp] max_page`; resource size caps → typed error при превышении.
3. `subscribe_events`: MCP notifications (SSE) ← EventBus (fold-дельты, тот же паттерн что UI-P04 EventDigest ≤64/frame); backpressure: slow consumer → drop+resub-hint (не блокировать consensus).
4. Auth поверх write-tools: `submit_tx`, `call_contract` (state-changing mode) требуют session (reuse AI-P06 session infra); read-tools — анонимны с rate limit (V-44 token bucket reuse).
5. CI: mcp-cli round-trip тест поднимается в CI (container/env без ручной установки — если невозможно, документировать причину в spec §9.1, FBP).
6. Threat model: обновить V-43/V-44 mitigation-статусы в `docs/security/THREAT_MODEL.md`; добавить MCP-специфичные векторы если найдены.
7. Тесты: pagination determinism, subscription latency-bound, auth-fail-closed, size caps.

**Артефакты:**
- `crates/strangecoin-mcp` extensions + `docs/spec/mcp_server.md` v1.2 + THREAT_MODEL update

**КГ:**
- [ ] Byte-identical determinism тест green; fuzz `mcp_determinism` расширен pagination-путями
- [ ] subscribe_events живой: майн блока → notification ≤1 кадр (тест)
- [ ] Write-tools без session → typed error (fail-closed)
- [ ] Pagination/caps: большой блок не уводит память (bounded тест)
- [ ] mcp-cli round-trip в CI ИЛИ задокументированная причина (FBP)
- [ ] Коммит `[AI-P07] mcp: hardening (determinism audit, pagination, EventBus subs, session auth, CI round-trip)`

---

### AI-P08. Real EscrowVault settlement + ACP lifecycle state machine

**Цель:** заменить `NoopEscrowVault` реальным on-chain settlement'ом и завершить ACP-жизненный цикл персистентной state machine — ключевой promise ADR-0030 («агенты эскроуят micropayments без централизованного marketplace»).

**Контекст:** AI-P03 создал `EscrowSettlement` trait + `NoopEscrowVault` (production-заглушка до AI-P04; AI-P04 её не закрывал). EscrowVault WAT-пример и `sc.value` host fn существуют. On-chain escrow — WASM-контракт (Stage 1.5 VM), deploy в devnet/testnet; ACP_SETTLE верифицирует txid (#24). Гейт: аменда ADR-0030 ДО кода.

**Задачи:**

1. ADR-0030 Amendment A: semantics settlement'а — states (NEGOTIATED → TASKED → SETTLED | REVOKED | TIMEOUT), кто может revoke, timeout = height-based (детерминизм), dispute-семантика (v1: без dispute — honest scope note).
2. On-chain `EscrowVault` контракт (Rust→WASM, из AI-P03 WAT-примера): deposit (agent, counterparty, amount, task_hash), settle (task_hash → release), revoke/refund (после timeout-height); deploy-скрипт + genesis-option для devnet (pre-deployed).
3. `RealEscrowVault` impl trait'а: `EscrowSettlement` вызывает deposit/settle через facade (in-process, как MCP backend), верифицирует on-chain txid (#24 — уже есть verify, добавить settle-путь), linkage: ACP_SETTLE message ↔ escrow txid ↔ contract state.
4. ACP state machine persistence: RocksDB `meta` CF (reuse AI-P03 nonce-путь): key `(agent_id, counterparty, task_hash)` → state+heights; восстановление после рестарта; replay-защита остаётся (#25).
5. Timeout handler: height-based sweep (tick-паттерн Stage 2) в net-handler: TASKED просрочен → auto-refund пометка в state machine (сам refund — on-chain tx от escrow-контракта invoke).
6. Rate limit ACP-путей settlement (V-44 reuse), fuzz: settlement decoder + state-machine transitions (proptest: недостижимые состояния, двойной settle).
7. Тесты: `tests/acp_settlement.rs` — двух-агентный e2e: negotiate→task→deposit→settle→balance-check; revoke после timeout; restart-node → state machine восстановлена.

**Артефакты:**
- ADR-0030 Amendment A, `acp/settlement.rs` + `RealEscrowVault`, EscrowVault WASM-контракт + deploy, `tests/acp_settlement.rs`, fuzz targets

**КГ:**
- [ ] NoopEscrowVault удалён из production-пути (остаётся только в тестах как mock — помечен)
- [ ] e2e settlement: средства реально двигаются on-chain (balance assert)
- [ ] Двойной settle / settle чужого task_hash / settle по несуществующему txid → typed errors (fail-closed)
- [ ] Restart-восстановление state machine (тест)
- [ ] Timeout — height-based, детерминирован (тест подменой высоты)
- [ ] Коммит `[AI-P08] acp: real EscrowVault settlement + persistent ACP lifecycle state machine`

---

### AI-P09. ACP/MCP SDK bindings + agent cookbook (LangChain / AutoGen / CrewAI)

**Цель:** довести AI-интеграцию до «point your agent at it»: клиентские байндинги ACP-протокола и MCP-каталога в трёх SDK + практический cookbook.

**Контекст:** ARCHITECT §19.2: AI Agent runtime подключается MCP (stdio | HTTP+SSE); ACP — P2P между агентами. AI-P05 даёт SDK-каркас; AI-P09 — протокольные байндинги высокого уровня и документацию. Зависимости: AI-P07 (стабильный MCP), AI-P08 (settlement), AI-P05 (SDK base). Можно выполнять параллельно с UI-треком.

**Задачи:**

1. ACP-байндинги: Rust `AcpClient` full (negotiate/task/settle/revoke с state machine client-side, mirror AI-P08), TS + Python — поверх node-RPC relay mode (`agent_acpSend` RPC-метод добавить в crates/strangecoin-api — direct P2P из браузерного/python-клиента невозможен, relay через собственный узел агента — документировать модель threat: узел агента доверенный).
2. MCP-каталог: SDK-хелперы типизированных вызовов 7 tools + 4 resources (codegen из mcp tool-описаний — single source of truth `crates/strangecoin-mcp` registry).
3. Cookbook `docs/agents/cookbook.md` (плюс в docs-website S4-ui-P03): (a) Claude/GPT подключение к ноде (mcp.json snippets), (b) LangChain tool для `get_balance`/`submit_tx`, (c) AutoGen двух-агентная ACP-сделка, (d) CrewAI задача с escrow-оплатой, (e) security notes (session keys, rotating, не держать корневую мнемонику в рантайме агента).
4. `agent_acpSend` RPC: relay подписанных ACP-конвертов через узел (replay-защита и rate limit — те же инварианты, что direct-путь; тесты parity direct-vs-relay).
5. Тесты: parity direct/relay, cookbook-фрагменты исполняемы (CI smoke: python example (b), ts example (a)).

**Артефакты:**
- SDK extensions (Rust/TS/Python), `agent_acpSend` RPC, `docs/agents/cookbook.md`, CI smoke

**КГ:**
- [ ] Parity-тест: direct P2P ACP и relay через RPC дают идентичный on-chain исход
- [ ] Cookbook-примеры (минимум 2) исполняются в CI smoke
- [ ] MCP tool-registry — single source of truth (codegen, ручные дубли удалены)
- [ ] Security notes присутствуют (rotating session keys, key isolation)
- [ ] Коммит `[AI-P09] sdk: ACP/MCP bindings (Rust/TS/Python) + agent cookbook + acp relay RPC`

---

### S4-ui-P01. Современный web UI блочного эксплорера (SPA) + ADR-0036 web stack

**Цель:** профессиональный веб-эксплорер Strangecoin: современный SPA поверх S4-core-P05 — «витрина» проекта и первая web-поверхность экосистемы.

**Контекст:** ADR-0031 закрепил eframe/egui для desktop-ноды — это НЕ противоречит web-треку: эксплорер/консоль — отдельные web-продукты (BACKLOG §2 S4-core-P05 «Block explorer (web-based)»). Токены дизайн-системы ADR-0031 (7×11 shades, spacing, typography, radius) переносятся в web как single source (S4-ui-P04 унифицирует). Гейт: ADR-0036 (web UI stack) ДО кода.

**Задачи:**

1. ADR-0036 «Web UI stack»: выбор фреймворка (кандидаты: (a) SolidJS/Svelte + Vite — лёгкий SPA без тяжёлого runtime; (b) React+Vite — экосистема; (c) server-rendered шаблоны + htmx — минимум зависимостей). Критерии: bundle size, a11y-инфраструктура, i18n, долгосрочная поддерживаемость, отсутствие тяжёлого supply-chain. Решение зафиксировать + pin-политика npm-зависимостей (lockfile + audit в CI).
2. `tools/explorer/web/`: SPA — страницы: обзор (tip, height, difficulty, emission, peers через `sc_*`), блок (tx-list, witness status), транзакция (receipt, events, gas, witness proof viewer), адрес (balance, nonce, history), контракт (ABI, storage, verify badge), search-bar (адрес/txid/height/hash).
3. Дизайн: токены ADR-0031 → CSS variables (генерация из TOML source of truth — подготовка S4-ui-P04), dark/light (system + toggle), responsive (mobile-friendly — это web, не desktop-egui), skeleton-loading.
4. i18n: en/ru/zh (reuse переводческой базы UI-P02 где применимо; web-ключи отдельным namespace).
5. A11y: WCAG AA — axe в CI (npm-тест), focus management, contrast gate (тот же порог что egui accessibility.rs).
6. Тесты: компонентные (vitest/аналог), axe CI, snapshot ключевых страниц, e2e на devnet (playwright opt-in).
7. Публикация: gh-pages/статический хостинг (build в CI, artifact), API-URL конфигурируем (не хардкод localhost).

**Артефакты:**
- ADR-0036, `tools/explorer/web/`, CI-джобы (build+axe), `docs/spec/ui_web.md`

**КГ:**
- [x] ADR-0036 принят ДО кода (гейт), stack зафиксирован с pin-политикой
- [x] Все 6 страниц работают против S4-core-P05 на devnet (e2e smoke) — 6-page HTTP smoke на записанных ответах S4-core-P05; live devnet не поднимает explorer (FBP в `docs/spec/ui_web.md` §9)
- [x] axe-CI green: 0 critical violations; contrast AA dark+light
- [x] i18n en/ru/zh: 100% ключей покрыты (139 ключей)
- [x] Search находит tx/address/height (golden-тест против backend-индексов)
- [x] Коммит `[S4-ui-P01] ui-web: explorer SPA + ADR-0036 web stack + a11y CI`

---

### S4-ui-P02. Agent Console — веб-панель агентов (activity feed, ACP inspector, escrow monitor)

**Цель:** web-консоль для наблюдения за ИИ-агентами: живой activity feed, инспектор ACP-сообщений, монитор эскроу — операционализация AI-позиционирования.

**Контекст:** UI-P05 добавил agent-activity экран в egui, но indexer/ACP/paymaster-строки там — явные stubs. S4-core-P07 (indexer) + AI-P08 (settlement) делают данные реальными — консоль потребляет их. Стек — S4-ui-P01 (гейт), общие токены.

**Задачи:**

1. `tools/agent-console/` (SPA, shared stack): (a) Activity feed — real-time (GraphQL subscription S4-core-P07): agent txs, batched txs, ACP events; фильтры agent_id/counterparty/type/height-range; (b) ACP inspector — timeline negotiate→task→settle/revoke с payload-декодом (canonical-JSON envelopes AI-P03) и escrow txid-ссылкой; (c) Escrow monitor — состояния AI-P08 state machine (NEGOTIATED/TASKED/SETTLED/REVOKED/TIMEOUT), суммарные объёмы; (d) Agent playground — вызов `agent_*` RPC с session-key auth (read-методы; write — только с явно введённым session, предупреждение); (e) MCP-каталог «point your agent here» — сгенерированные snippets подключения.
2. Real-data policy: НИ одного mock-данных в production-режиме; deterministic mock-mode — только для component-тестов (прецедент UI-P04 backend seams).
3. A11y + i18n + dark/light — те же гейты, что S4-ui-P01 (общая библиотека компонентов — вынести в `tools/web-kit/` shared).
4. Тесты: component + axe CI + snapshot; e2e: 2-агентная ACP-сессия на devnet → события видны в консоли ≤ задержки indexer.

**Артефакты:**
- `tools/agent-console/`, `tools/web-kit/` (shared), ADR-0031 Amendment F (web-консоль поверх design system)

**КГ:**
- [ ] Activity feed показывает РЕАЛЬНЫЕ ACP/batched события (e2e-тест, 0 stubs)
- [ ] ACP inspector декодирует все 4 типа сообщений и линкует escrow txid
- [ ] Escrow monitor отражает state machine AI-P08 (включая TIMEOUT после подмены высоты)
- [ ] axe-CI 0 critical; i18n 100% en/ru/zh
- [ ] Коммит `[S4-ui-P02] ui-web: agent console (activity/ACP inspector/escrow monitor)`

---

### S4-ui-P03. Faucet web UI + documentation website (gh-pages)

**Цель:** веб-приёмная faucet'а и сайт документации — публичное лицо проекта (ROADMAP Этап 4: «Documentation website»).

**Контекст:** faucet backend — S4-core-P06; docs — gh-pages branch уже существует (README badge Pages). Стек — S4-ui-P01. Документация — генерируемая: ADR/SCIP/rpc-спека из репозитория.

**Задачи:**

1. Faucet UI (`tools/faucet/web/` или страница в explorer SPA): форма адреса + captcha-виджет, статус лимита, txid-подтверждение, ссылка на explorer; honest error-состояния (rate-limited, captcha-failed, chain-mismatch).
2. Documentation website (`docs-site/`): генератор (mdBook ИЛИ Zola/аналог — зафиксировать в ADR-0036 amendment) → gh-pages: (a) Getting started (build/run), (b) Agent quickstart — MCP подключение (Claude/GPT/mcp-cli snippets из AI-P09 cookbook), SDK install (TS/Python), first-ACP-сделка; (c) API reference — генерация из `docs/spec/rpc_api.md` + OpenAPI (S4-core-P01/P05); (d) ADR/SCIP browse — автогенерация индексов из `docs/ADR/`, `docs/SCIP/`; (e) runbooks (devnet, faucet, metrics).
3. CI: build docs-site на каждый merge → Pages deploy; link-check; версия-баннер (тег).
4. A11y/i18n сайта: EN-primary (публичный международный проект), ru/zh для ключевых страниц (quickstart) — честный scope, не обещать 100%.

**Артефакты:**
- `tools/faucet/web/`, `docs-site/`, CI Pages-джоба

**КГ:**
- [ ] Faucet: успешный fund → txid виден в explorer (e2e на devnet)
- [ ] Rate-limit/captcha ошибки отображаются human-readable (не raw JSON)
- [ ] Docs-site деплоится из CI, link-check green, ADR-индекс автогенерирован
- [ ] Agent quickstart: mcp.json snippet копируется и работает против devnet (smoke)
- [ ] Коммит `[S4-ui-P03] ui-web: faucet UI + documentation website (gh-pages CI)`

---

### S4-ui-P04. Дизайн-система 2.0: единые токены web+egui, тёмная тема, a11y-аудит финал

**Цель:** закрыть UI-трек: один source of truth токенов для egui-десктопа и web-продуктов, сквозной a11y-аудит, финальная полировка.

**Контекст:** ADR-0031 определяет токены для egui; S4-ui-P01..P03 сгенерировали CSS из тех же значений ad-hoc. Единый source устраняет расползание. Финал перед S4-VER-P01.

**Задачи:**

1. Token source of truth: `assets/design/tokens.toml` (цвета 7×11 shades, spacing, typography, radius, shadow) → codegen: (a) egui palette (`crates/strangecoin-ui/src/tokens.rs` — генерируется build.rs/скриптом), (b) CSS variables (`tools/web-kit/tokens.css`). Codegen детерминирован, snapshot-тест на стабильность.
2. Тёмная/светлая тема: одинаковые семантические имена на обеих платформах (surface/primary/danger/...); переключение в web — system+toggle; в egui — `[ui] theme` (уже есть) — синхронизировать имена.
3. A11y финал: сквозной аудит — egui accessibility.rs + web axe против ОДИНАКОВОГО набора пар токенов; контраст-гейт единый (тест читает tokens.toml, проверяет AA для обоих рендеров); focus/keyboard-навигация web-компонентов (axe + ручной чек-лист в `docs/spec/ui_professional.md` §7.4.1 обновление).
4. i18n унификация: единый каталог ключей (egui fluent + web JSON/i18next генерируются из одного source `assets/design/i18n/*.ftl`); CI-гейт: 100% ключей en/ru/zh во всех продуктах.
5. Полировка: консистентность экранов egui (UI-P03..P05) с новыми токенами — регрессия snapshots (insta) обновляется осознанно, diff-ревью.
6. Документация: `docs/spec/ui_professional.md` v2.0 (токены-пайплайн, платформы, a11y-процесс).

**Артефакты:**
- `assets/design/tokens.toml` + codegen + обновлённые ui/web продукты + spec v2.0

**КГ:**
- [ ] Токены: один TOML → egui + CSS, ручных дублирующих значений нет (grep-гейт)
- [ ] Контраст AA проходит для обоих рендеров из одного теста
- [ ] i18n: CI-гейт 100% ключей en/ru/zh (egui + web)
- [ ] insta/web snapshots обновлены, diff-ревью зафиксировано в коммите
- [ ] Коммит `[S4-ui-P04] ui: design tokens single source (toml→egui+css), a11y/i18n unified`

---

### S4-res-P01. Wire snapshot sync (GET_SNAPSHOT P2P) — residual ADR-0026

**Цель:** перевести snapshot-синхронизацию из file-based (S3-P13) в P2P-протокол: новый wire-механизм, capability gating, rate limit — закрыть withholding-риск.

**Контекст:** RESIDUAL_RISKS_STAGE4_PLUS §1: file-based snapshot не детектирует подмену на транспортном слое; P2P-транспорт требует нового wire-сообщения, rate-limit class, capability gating, взаимодействия с Erlay/compact (новый attack surface в strangecoin-net). Гейт: аменда ADR-0026 (§Transport residual) ДО кода.

**Задачи:**

1. ADR-0026 Amendment B: GET_SNAPSHOT/ SNAPSHOT_CHUNK wire-семантика — chunking (size cap), commitment-first (header+root до chunk'ов — verify до загрузки), freshness (height gossip: запрашивающий отвергает snapshot старше N от своего tip — закрывает freshness-risk §1), capability gating (announce в version/handshake).
2. `strangecoin-net`: message types, handler (reuse commitment verify S3-P13 fail-closed), rate-limit class (отдельный bucket), peer-scoring за мусорные chunk'ы.
3. Node: sync-режим «snapshot-first» (config `[sync] snapshot_peers`), fallback full-replay (availability: withholding → honest degrade, лог warn).
4. Тесты: e2e новый узел синкается через wire-snapshot без full chain (заменяет/дополняет tests/snapshot_sync.rs), forged chunk / wrong network_id / stale snapshot → reject (reuse 4-step verify), rate limit срабатывает.
5. THREAT_MODEL: новые векторы (V-48+ кандидаты) — eclipse-подмена snapshot-пира, chunk-flood.

**Артефакты:**
- ADR-0026 Amendment B, net+node impl, `tests/snapshot_wire.rs`, THREAT_MODEL update

**КГ:**
- [x] Новый узел синхронизируется P2P-snapshot'ом (e2e green — `tests/snapshot_wire.rs`, 7/7)
- [x] Forgery/staleness/network-mismatch → fail-closed reject (все 4 шага verify на wire-пути — storage `verify_bytes` + wire `check_snapshot_header`)
- [x] Rate limit + capability gating enforced (тесты — отдельные bucket'ы, `SnapshotViolation`, HELLO bit `0x10`)
- [x] Fallback на full-replay при недоступности snapshot-пиров (тест `withholding_degrades_to_full_replay` + pre-start warn)
- [x] Коммит `[S4-res-P01] net: wire snapshot sync (GET_SNAPSHOT, commitment-first, capability gating)` — создан отдельным коммитом перед S4-res-P02

---

### S4-res-P02. Wire witness integration (gossip/sync relay) + witness decoder fuzz

**Цель:** релеить state-witness'ы по сети (сейчас — node-API only, S3-P11) и добавить coverage-guided fuzz decoder'а.

**Контекст:** RESIDUAL_RISKS §1: «блоки с отсутствующим/подделанным witness на wire-пути не эксплуатируются только потому, что witness ещё не ходит по сети». Fuzz target `state_witness_decode` — прямой предписанный fix path. Гейт: аменда ADR-0024 (wire-семантика witness) ИЛИ объединить с S4-res-P01 амендой — зафиксировать в одном документе протокольных аменд.

**Задачи:**

1. Wire:Witness-релей в sync/gossip (опционально к блоку — light-пиров модель: full-нода может запросить witness по hash), канонический codec v1 (WITNESS_FORMAT_VERSION=1 — без bump, bump в S4-res-P03).
2. Verification на приёме: `verify_incoming_block_with_witness` в wire-пути; missing/forged → fail-closed (peer-score penalty).
3. Fuzz: `fuzz_targets/state_witness_decode.rs` в CI nightly matrix (прецедент S2-P21 matrix #11).
4. Light-client e2e: light-пир верифицирует блок по wire-witness без полного state (расширение tests/stateless_light_client.rs на сетевой путь).
5. Deep-history mitigation (RESIDUAL §1 последний): опциональный witness-cache LRU на full-ноде (reuse CachedEngine-паттерн) — смягчает O(height) replay для частых запросов (конфиг `[sync] witness_cache_capacity`, 0=off).

**Артефакты:**
- net witness relay + fuzz target + e2e + аменда ADR-0024

**КГ:**
- [x] Witness ходит по wire: light-пир верифицирует через сеть (e2e green, `tests/stateless_light_client.rs`)
- [x] Forged/missing witness на wire → reject + peer penalty (тест: `WitnessViolation::Forged`)
- [x] Fuzz target в CI matrix, 0 crash-баз (15-я цель `nightly.yml`; coverage-run — CI-only, локально stub-harness 8 входов / 0 паник)
- [x] Witness-cache опционален, детерминирован (LRU evict не влияет на verification-результат)
- [x] Коммит `[S4-res-P02] net: witness wire relay + decoder fuzz + light-client network e2e`

---

### S4-res-P03. Stateless VM verification (вариант A) — WITNESS_FORMAT_VERSION=2

**Цель:** снять ограничение BF-S3-P03: light-клиент верифицирует блоки с `Create`/`Call` через witness с storage-sibling proofs.

**Контекст:** RESIDUAL §1: вариант A требует storage-sibling proofs в witness, VM-доступа в verify-пути и bump `WITNESS_FORMAT_VERSION` → 2; «wire bump — SCIP» (post-mainnet), сейчас pre-mainnet — допустим как breaking в Changelog 4.0.0 (прецедент witness codec v1 в Changelog 3.0.0). Fail-closed семантика v1 сохраняется для старых пиров (capability/negotiation).

**Задачи:**

1. ADR-0024 Amendment C: witness v2 формат — storage-sibling proofs (SMT-пути touched контрактов), VM-газ-лимиты verify-пути, graceful v1/v2 negotiation.
2. Core: `verify_block_stateless` расширяется — reconstructed partial state + VM execution в verify-пути (gas-bounded, deterministic); core остаётся 0 I/O.
3. Codec v2: кодек + golden vectors + proptest; decoder принимает v1 (read-only) и v2.
4. Differential: serial full-верификация vs stateless-VM-верификация — byte-identical outcomes на контрактных блоках (корpus из VM-тестов Stage 1.5).
5. Node: light-путь больше не reject'ит Create/Call typed-ошибкой (v2); e2e: контрактный блок верифицируется light-клиентом.
6. Fuzz: witness v2 decoder; gas-exhaustion в verify-пути → bounded отказ (не DoS).

**Артефакты:**
- ADR-0024 Amendment C, core witness v2, differential tests, Changelog 4.0.0 breaking-заметка

**КГ:**
- [x] Differential-тест: full vs stateless вердикт совпадает на перечисленном контракт-корпусе (`tests/stateless_vm_differential.rs`; FBP — 4 кейса вместо всего VM-корпуса Stage 1.5, исключения wall-clock/wasmtime-only задокументированы в BACKLOG §4, строка S4-res-P03)
- [x] v1-пиры не ломаются (negotiation-тест), v2 fail-closed на битых proofs
- [x] Verify-путь газ-bounded (exhaustion-тест)
- [x] Breaking change зафиксирован в Changelog 4.0.0 (pre-mainnet, SCIP-note для post-mainnet)
- [x] Коммит `[S4-res-P03] core: witness v2 stateless VM verification (storage-sibling proofs)` — `592d886`; ADR-0024 Amendment E закоммичен в том же атомарном коммите (FBP BF-S4-P09, `analytics/retro-stage4.md`)

---

### S4-res-P04. Wallet crate extraction + legacy-migrate removal + ops packaging (Docker/systemd)

**Цель:** housekeeping-промпт: strangler-вынос wallet, закрытие окна миграции LevelDB, ops-упаковка (ROADMAP Этап 4 operations).

**Контекст:** ARCHITECT §10.5: wallet → отдельный крейт (Stage 4+); BACKLOG §6 «Wallet перенос в отдельный крейт | 4+». `rusty-leveldb` dev-dep — «умирающий деп» (AGENTS pin policy): удалить после окна миграции. Anti-goals: metrics/Docker/systemd — Stage 4 operations (metrics закрыт S4-core-P08; Docker/systemd — здесь). Release sign fix (BF-S3-P05 хвост) — verify-прогон.

**Задачи:**

1. `crates/strangecoin-wallet/`: перенос `src/wallet/` (keystore, keys, HD из S4-core-P02) по strangler-паттерну (прецедент storage S3-P04..P07): trait-шов → перенос → монолит re-export shim → удаление shim.
2. `rusty-leveldb`: удалить dev-dep + `tests/common/legacy_reader.rs` + пример `migrate-leveldb` (окно миграции объявлено закрытым — Согласовать в коммите: fail-closed проверка `.leveldb` в узле ОСТАЁТСЯ с сообщением «convert via v3 tooling», сам tooling удаляется; user-facing doc-заметка в Changelog).
3. Docker: multi-stage Dockerfile (сборка + runtime image, non-root, healthcheck на RPC), docker-compose (node+devnet+faucet+explorer-backend+indexer+metrics — вся экосистема Stage 4 одним профилем).
4. systemd unit + runbook (`docs/ops/`): headless-нода, [rpc]/[metrics] конфиг-профили, log-ротация tracing.
5. Release pipeline follow-up (BF-S3-P05): verify sign-job retry работает (workflow_dispatch dry-run, документировать), полный набор ассетов v4-тега — 6 бинарей + SHA256SUMS + cosign (проверка в S4-VER-P02).

**Артефакты:**
- `crates/strangecoin-wallet/`, Docker/compose, systemd unit, `docs/ops/`, Changelog-заметки

**КГ:**
- [x] Wallet-крейт: `cargo tree -i strangecoin-wallet` чистый, монолит — только shim-free оркестрация
- [x] `cargo tree --edges no-dev -i rusty-leveldb` пуст И dev-dep удалён (grep-гейт)
- [x] `.leveldb` на диске → fail-closed понятная ошибка (тест)
- [x] `docker compose up` поднимает экосистему (smoke: RPC+explorer+faucet отвечают) — CI/ops-only: на хосте нет Docker daemon; проверка конфигурации `docker compose config --quiet` в CI, live-smoke не верифицирован локально (FBP в `docs/stage4/STAGE4_SUMMARY.md` §5 #2, BACKLOG §4 S4-res-P04)
- [x] systemd unit валиден (`systemd-analyze verify`) — CI-only (нет systemd на хосте; stub ExecStart в CI)
- [x] Коммит `[S4-res-P04] ops: wallet crate extraction + leveldb tooling removal + docker/systemd packaging` — `af876d9` + `8a8eaeb` (CI); ADR-0028 Amendment E / ADR-0008 note в том же коммите (FBP BF-S4-P09, `analytics/retro-stage4.md`)

---

### S4-VER-P01. Регрессия 26 инвариантов + threat model v4.0 + residual risks Stage 5+

**Цель:** верификационный промпт (прецедент S3-P14): регрессия всех инвариантов, актуализация threat model, фиксация Stage 5+ residuals.

**Контекст:** инварианты 26/26 (Stage 0-3, `docs/stage3/INVARIANTS_ENFORCED.md`) не должны быть ослаблены ни одним S4-промптом; Stage 4 добавляет surface (RPC/MCP/ACP/indexer/faucet) — новые векторы. Выполняется СТРОГО после всех прочих промптов (гейт §3 #5).

**Задачи:**

1. `docs/stage4/INVARIANTS_ENFORCED.md`: прогнать 26 baseline + новые Stage 4 инварианты-кандидаты: #27 RPC write fail-closed (подпись в узле off по умолчанию), #28 MCP determinism (outputs pure), #29 ACP replay/escrow linkage (#24/#25 на всех путях direct+relay), #30 indexer reorg-consistency. Каждый — с evidence (тест/фаззер/CI).
2. `docs/stage4/THREAT_MODEL_STAGE4.md`: STRIDE по новой поверхности: JSON-RPC (public port), WS floods, MCP write-tools session abuse, ACP relay spoofing, faucet draining, indexer reorg-искажение, web-UI XSS/CORS (explorer/console), supply-chain npm (ADR-0036 pins). Обновить `docs/security/THREAT_MODEL.md` → v4.0.
3. `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md`: paymaster/AA/EIP-1559 (Stage 5), mobile UI, Go/Java/C++ SDK, ACP-over-gossip relay, ZK-ACP, MCP spec upgrade, WIT Component Model, threshold encryption, peer-scoring weights/TOFU (Stage 4+/6 carry-over), TLA+ network (Stage 6).
4. Determinism checklist Stage 4: RPC golden-ответы, MCP byte-identical, ACP height-based timeouts, indexer height-ordered, faucet wall-clock — изолирован в ops-слое (не консенсус).
5. Полный регресс-прогон: `cargo test --workspace` + clippy + fuzz-дым (nightly targets) + web (axe/vitest) — записать счётчики (база 101 suite/912 passed + Stage 4 добавления).

**Артефакты:**
- `docs/stage4/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE4,RESIDUAL_RISKS_STAGE5_PLUS}.md`

**КГ:**
- [ ] 26 baseline инвариантов: green с evidence; новые #27..#30 задокументированы
- [ ] Threat model v4.0 покрывает всю новую поверхность, каждый вектор — mitigation или явный residual
- [ ] Determinism checklist заполнен без «не проверено»
- [ ] Полный регресс green (цифры зафиксированы в документе)
- [ ] Коммит `[S4-VER-P01] verify: stage4 invariants (26+N), threat model v4.0, residual risks`

---

### S4-VER-P02. DoD-верификация Stage 4 + Changelog 4.0.0 + тег `v4.0.0-stage4`

**Цель:** закрыть Stage 4 (прецедент S3-P15): сверка DoD Этапа 4, Changelog, версии, annotated tag, release-проверка (урок BF-S3-P05).

**Контекст:** выполняется строго после S4-VER-P01. Тег ставится только когда все критерии ниже green; «done» — только через тег (retro §8.1).

**Задачи:**

1. DoD-таблица (mapping на ROADMAP Этап 4 + BACKLOG §2/§5 — см. §4 этого файла): каждый критерий → evidence (коммит/тест/CI) → статус; отклонения — FBP явно (прецедент S3-P15 §6).
2. Honesty-аудит Stage 4: grep-гейты — 0 hardcoded fixture-данных в production RPC/UI; все stub-методы возвращают typed errors со ссылкой на Stage 5+; README бейджи соответствуют фактам.
3. `Changelog.md`: секция `## 4.0.0 — Dev-experience + AI agents (JSON-RPC, SDK, devnet, indexer, explorer, faucet, MCP hardening, ACP settlement, web UI)`; breaking-список (witness v2, RPC surface, config keys) — pre-mainnet.
4. Версии: root `4.0.0`; новые крейты — первые релизы `0.1.0` (strangecoin-wallet, strangecoin-indexer, strangecoin-sdk); существующие — по семантике (core 4.0.0, storage 0.2.0 если schema-аменды, mcp/ui/api — 0.x → 0.x+1).
5. Tag: annotated `v4.0.0-stage4`; release pipeline: полный набор ассетов (6 платформ + SHA256SUMS + cosign) — проверка по уроку BF-S3-P05 (preflight-гейт иммутабельности, sign retry); при failure — задокументировать run-id и не ставить «verified».
6. `docs/stage4/STAGE4_SUMMARY.md`: сводка (таблица промптов, verification runs, параллельность), AGENTS.md §Active Stage → Stage 4 COMPLETE (в том же коммите, FBP10).

**Артефакты:**
- `docs/stage4/STAGE4_SUMMARY.md`, Changelog 4.0.0, версии, tag `v4.0.0-stage4`

**КГ:**
- [ ] DoD §4: 100% критериев green или задокументированный FBP
- [ ] Honesty-гейты green (0 hardcoded, stubs typed)
- [ ] Changelog/версии/tag согласованы (версии в Cargo.toml == Changelog == tag)
- [ ] Release: ассеты полные ИЛИ failure задокументирован с run-id (не верифицировано + причина — FBP-правило)
- [ ] Коммит `[S4-VER-P02] release: stage4 dod verification + changelog 4.0.0 + tag v4.0.0-stage4`

---

## 3. Жёсткие гейты (dependency gates) — сводка

| # | Гейт | Нарушение = отказ в ревью |
|---|------|---------------------------|
| 1 | Тег `v3.0.0-stage3` (origin peel `23f4641`) подтверждён до S4-core-P01/любого промпта | прецедент precondition Stage 3 |
| 2 | ADR-0036 до S4-ui-P01; аменда ADR-0030 до AI-P08; аменды ADR-0026/0024 до S4-res-P01/P02/P03 | «ADR до кода»; фактически в Stage 4 — same-commit ADR+code, FBP в `docs/stage4/STAGE4_SUMMARY.md` §5 #9 и `analytics/retro-stage4.md` §3 (BF-S4-P09) |
| 3 | S4-core-P01 → AI-P06/S4-core-P03/S4-core-P05; S4-core-P07 → AI-P06/S4-ui-P02; S4-core-P02 → S4-core-P04 → S4-core-P06/AI-P05 | карта §1 |
| 4 | AI-P08 → AI-P05 (SDK ACP-хелперы требуют settlement; иначе honesty-нарушение) | honesty rule |
| 5 | S4-VER-P01 после всех; S4-VER-P02 после S4-VER-P01 | прецедент S3-P14→S3-P15 |
| 6 | Тег `v4.0.0-stage4` — только после 100% DoD-критериев §4 | FBP10, прецедент S3-P15 |

Параллельность: core (P01,P02) ∥ AI (P07,P08,P09 — после precondition) ∥ residual (S4-res-P01..P03) ∥ (S4-res-P04 после P02 для HD-переноса); UI-трек — после соответствующих core-бэкендов.

---

## 4. Покрытие DoD Этапа 4 (ROADMAP.md «Этап 4» + BACKLOG §2)

| Критерий Этап 4 | Закрывающий промпт(ы) |
|---|---|
| `crates/strangecoin-api/` JSON-RPC (eth_*, sc_*, WS-subscribe, CLI) | S4-core-P01 (+CLI wallet — P02) |
| HD Wallet BIP-39/44 + SLIP-44 + Ledger | S4-core-P02 |
| SDK `cargo-strangecoin` (new/test/deploy/verify/fuzz) | S4-core-P03 |
| Local devnet (prefund, mine, fork) | S4-core-P04 |
| Block explorer (web) | S4-core-P05 + S4-ui-P01 |
| Testnet faucet (rate limit, captcha) | S4-core-P06 + S4-ui-P03 |
| Indexer (GraphQL, events, agent activity) | S4-core-P07 |
| Metrics (Prometheus, OpenTelemetry) | S4-core-P08 |
| MCP server (tools/resources/transports/determinism/signature) | AI-P02 (done) + AI-P07 |
| ACP transport (wire, escrow #24, replay #25, rate limit) | AI-P03 (done) + AI-P08 |
| Agent JSON-RPC surface (live, без hardcoded) | AI-P04 (done) + AI-P06 |
| Agent SDK (Rust/TS/Python) + agent devnet + 3-agent e2e | AI-P05 |
| ACP/MCP bindings + cookbook (LangChain/AutoGen/CrewAI) | AI-P09 |
| Professional UI (egui design system, screens, a11y, i18n, strangler) | UI-P01..P05 (done) + S4-ui-P04 |
| Современный web UI (explorer, agent console, faucet, docs) | S4-ui-P01..P03 (дополнение этого плана) |
| IDE support (rust-analyzer, formatter, linter для контрактов) | частично S4-core-P03 (шаблоны+clippy-правила); полный IDE-трек — см. §5 anti-goals (переносится, ROADMAP-строка не блокирует тег при FBP) |
| Fuzzing harness (VM, host fns, serialization) | S4-res-P02/P03 fuzz + существующие targets; расширение — S4-VER-P01 |
| Wire snapshot sync / witness wire / witness v2 (residual Stage 3) | S4-res-P01/P02/P03 |
| Wallet crate / legacy-migrate removal / Docker+systemd ops | S4-res-P04 |
| Invariants + threat model + DoD + tag | S4-VER-P01/P02 |

---

## 5. Что НЕ входит в Stage 4 (явно отложено — anti-goals, BACKLOG §5)

| Item | Stage | Причина |
|---|---|---|
| Paymaster full impl (`agent_sponsorTx` real) | 5 | Stage 4 — honest typed stub (ADR-0032) |
| Account Abstraction protocol-level | 5 | Stage 4 — batched tx через WASM-контракт; AA — SCIP-0002 |
| EIP-1559 fee market | 5 | Stage 4 — фикс. gas price (инвариант #20 — SCIP) |
| Mobile UI (iOS/Android) | 5+ | ADR-0033; desktop — eframe/egui pin (ADR-0031) |
| Go/Java/C++ SDK | 5+ | Stage 4 — Rust+TS+Python (BACKLOG §5) |
| Wire ACP-over-gossip (relay через third peer) | 5+ research | Stage 4 — direct P2P + собственный узел-relay (AI-P09); ADR-0034 |
| ZK-proofs для ACP escrow | 6+ | Stage 4 — on-chain txid verification (ADR-0035) |
| ACP formal spec → TLA+ | 6+ | informal spec; TLA+ network — Stage 6 |
| MCP spec upgrade (post-2024-11-05) | 5+ | pin ADR-0029; аменда при стабилизации |
| egui a11y maturity / Tauri migration (desktop) | 5+ | ADR-0031 amendment или ADR-0036-конфликт разрешить renumbering'ом |
| Threshold encryption mempool / MEV | 5 | ROADMAP Этап 5 |
| Verkle/state expiry/receipts prune/state rent | SCIP | carry-over Stage 3 (consensus) |
| Block-STM | 6 | carry-over |
| SCIP-0001 (genesis key) + BUG-S1-013/015 | mainnet freeze | вне Stage 4 |
| Полный IDE-трек (rust-analyzer plugin и пр.) | 4+/5 | ROADMAP-строка Этап 4 выполняется минимально (S4-core-P03 шаблоны/clippy); перенос если capacity — FBP в S4-VER-P02 |

---

## 6. Связь с другими документами

- `analytics/ARCHITECT.md` §15 (anti-goals), §17 (PR-чек-лист), §19 (AI Agent orientation) — принципы каждого промпта.
- `analytics/ROADMAP.md` Этап 4 — DoD-источник (§4 этого файла).
- `analytics/BACKLOG.md` — статусы; каждый закрытый промпт двигается §1/§2 → §4 (process §7 BACKLOG).
- `docs/ADR/0028..0031` — AI/UI-решения; новые аменды/ADR-0036 — через этот план.
- `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` — источник residual-трека (S4-res-*).
- `docs/stage3/THREAT_MODEL_STAGE3.md` (V-43..V-47) — mitigation-хвосты для AI-P07.
- `analytics/prompt-stage3.md` §8..§14 — формат-прецедент extension-промптов; retro §8.1 (FBP10, honesty) — процесс.
- `docs/stage3/STAGE3_SUMMARY.md` §7.1 (BF-S3-P05) — release-уроки для S4-VER-P02.

---

*План: 23 промпта = 8 core (S4-core-P01..P08) + 5 AI (AI-P05..AI-P09) + 4 modern-UI (S4-ui-P01..P04) + 4 residual (S4-res-P01..P04) + 2 verification (S4-VER-P01..P02). Каждый промпт — атомарный коммит с ID. Выполнение — строго по гейтам §3.*
