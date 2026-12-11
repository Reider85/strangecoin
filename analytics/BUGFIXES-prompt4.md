# BUGFIXES-prompt4.md — Промпты на устранение недочётов реализации Stage 4

**Версия:** 1.0
**Дата:** 2026-12-09
**Источник:** аудит реализации всех 23 промптов `analytics/prompt-stage4.md` (S4-core-P01..P08, AI-P05..P09, S4-ui-P01..P04, S4-res-P01..P04, S4-VER-P01..P02) против фактического кода репозитория на HEAD `52a121a` (2026-12-08), annotated tag `v4.0.0-stage4` (target == HEAD), `docs/stage4/STAGE4_SUMMARY.md` (DoD 20/20), Changelog 4.0.0, `docs/stage4/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE4,RESIDUAL_RISKS_STAGE5_PLUS}.md`.

---

## 0. Сводка аудита (попромптная оценка реализации)

Тег `v4.0.0-stage4` стоит на HEAD, все 23 коммита с ID промптов существуют, DoD-таблица 20/20 с развёрнутыми FBP. Качество большинства артефактов **высокое**: сквозных подделок «стаб под видом live» не найдено — все деградации (SigningNotSupported, IndexerUnavailable, gasPrice=0, DEVNET ONLY, cargo-fuzz absence, `NotImplementedUntilStage5`) реализованы как честные типизированные отказы. Ниже — счётчик недочётов по каждому промпту (CRITICAL — пункт спеки отсутствует и не раскрыт; MAJOR — реализовано с нарушением семантики спеки/КГ; MINOR — косметика/покрытие):

| Промпт | Статус | CRIT | MAJ | MIN | Комментарий по качеству |
|--------|--------|------|-----|-----|------------------------|
| S4-core-P01 (JSON-RPC + wiring) | ✅ | 0 | 0 | 3 | 18 методов, wiring, WS, rate limit, determinism-тест — всё живое; getLogs tip-only, нет RPC-теста невалидной подписи |
| S4-core-P02 (HD wallet) | ✅ | 0 | 0 | 1 | Настоящие Trezor-векторы, ADR-0028 Am.A в коммите; нет log-capture-теста гигиены мнемоники |
| S4-core-P03 (SDK) | ✅ | 0 | 0 | 2 | RpcClient/verify/signer честные; `examples/sdk_*` отсутствует, fuzz — обёртка-заглушка (honest FBP) |
| S4-core-P04 (devnet) | ✅ | 0 | 0 | 2 | Все КГ закрыты тестами; нет авто-майна по tx, ретаргет фиксируется craft-путём, а не genesis-параметром |
| S4-core-P05 (explorer backend) | ❌ | 1 | 2 | 2 | Пагинация/O(1)-поиск/405/OpenAPI-синк — образцово; **eth_call-прокси отсутствует и не раскрыт в FBP** |
| S4-core-P06 (faucet) | ⚠️ | 0 | 2 | 0 | Персистентные UTC-day квоты, chain_id fail-closed — добротно; лимит «1 req/IP/day» вырождается за reverse proxy, капча неработоспособна out-of-the-box |
| S4-core-P07 (indexer) | ⚠️ | 0 | 1 | 2 | EventBus, reorg-rollback, live `agent_getActivity` — честно; custom subgraphs — мёртвый код, док завышает |
| S4-core-P08 (metrics) | ⚠️ | 0 | 2 | 1 | Экспортер детерминирован; tip lag/faucet health/sync status — константные заглушки, OTel span-корреляция не инструментирована |
| AI-P05 (agent SDK) | ⚠️ | 0 | 1 | 1 | 3-agent e2e настоящий (2 on-chain эскроу); agent devnet не поднимает N нод, batched-tx пример отсутствует |
| AI-P06 (live agent_*) | ✅ | 0 | 0 | 4 | Hardcoded устранён, сессии height-based; фиктивные поля `has_more`/`pending` в live-ответах, e2e не в CI |
| AI-P07 (MCP hardening) | ✅ | 0 | 0 | 3 | Пагинация/события/auth — живые; `call_contract` state-changing режим провисает, «cp]»-коррупция строк |
| AI-P08 (real escrow) | ✅ | 0 | 0 | 3 | RealEscrowVault с реальным движением средств, restart-восстановление; WAT вместо Rust→WASM (honest FBP) |
| AI-P09 (bindings + cookbook) | ✅ | 0 | 0 | 1 | Parity direct/relay настоящий; cookbook-примеры в CI подменены mock-прокси-скриптами |
| S4-ui-P01 (explorer SPA) | ⚠️ | 0 | 2 | 0 | 139 i18n-ключей ×3, axe, 6-страничный smoke подтверждены; **гейт «ADR-0036 до кода» недоказуем (один коммит), playwright-e2e не существует, на него ссылаются ADR и спека** |
| S4-ui-P02 (agent console) | ⚠️ | 0 | 1 | 3 | Live GraphQL subscription, ACP inspector, Timeout — реальные; «суммарные объёмы» эскроу всегда `Unavailable` при заявке дока |
| S4-ui-P03 (faucet UI + docs) | ✅ | 0 | 0 | 0 | Чисто: human-readable ошибки, mdBook pinned, Pages + link-check, mcp.json smoke |
| S4-ui-P04 (design tokens 2.0) | ✅ | 0 | 0 | 0 | Чисто: grep-гейт 0 дубликатов, i18n-паритет 12 каталогов, единый контраст-тест |
| S4-res-P01 (wire snapshot) | ⚠️ | 0 | 1 | 2 | Настоящий P2P e2e 7/7, все КГ подтверждены; **ADR-0026 Am.B в том же коммите, что и код («до кода» — на бумаге)** |
| S4-res-P02 (witness wire + fuzz) | ⚠️ | 0 | 1 | 1 | Fuzz №15 в nightly, Forged-penalty тест; ADR-0024 Am.D — тот же коммит, что и код |
| S4-res-P03 (witness v2) | ⚠️ | 0 | 1 | 2 | Sibling proofs, gas-bound, negotiation — полно; ADR-0024 Am.E — тот же коммит, differential-корпус из 4 кейсов |
| S4-res-P04 (wallet crate + ops) | ✅ | 0 | 0 | 3 | «Stub ExecStart» — легитимный CI-приём; остаточное `./data/leveldb` в config.toml, «cp]»/«etrics]» в доках |
| S4-VER-P01 (инварианты + threat model) | ✅ | 0 | 0 | 0 | 30 инвариантов с evidence, STRIDE по новой поверхности, residual risks Stage 5+ |
| S4-VER-P02 (DoD + Changelog + tag) | ⚠️ | 0 | 1 | 0 | Версии/Changelog/tag согласованы (indexer 0.2.0 — honest FBP); **STAGE4_SUMMARY §Parallelism «Все гейты соблюдены» противоречит git-истории по гейту «ADR до кода»** |

**Итого: 1 CRITICAL, 15 MAJOR, 36 MINOR. 12/23 промптов — без CRITICAL/MAJOR (из них 2 без единого замечания: S4-ui-P03, S4-ui-P04); 10 — с MAJOR; 1 — с CRITICAL (S4-core-P05).** Системный дефект один — процессный: гейт «ADR/аменда ДО кода» (§3 #2) во всех пяти случаях (ADR-0036, ADR-0026 Am.B, ADR-0024 Am.D/Am.E, + ADR-0030 Am.A в AI-P08) исполнен «в одном коммите с кодом», при этом BACKLOG и тексты амендов заявляют «перед кодом».

Ниже — 9 промптов на устранение (BF-S4-P01..P09), в формате `prompt-stage4.md` (§0 контекст-блок `prompt-stage4.md` вставлять при отправке агенту отдельно).

---

## 1. Карта зависимостей промптов-исправлений

```
BF-S4-P01 (explorer: eth_call + events + indexer-линк) ──┐
BF-S4-P02 (faucet: XFF + captcha)                        │── независимы друг от друга,
BF-S4-P03 (indexer: subgraphs end-to-end)                │   каждый = 1 атомарный коммит
BF-S4-P04 (metrics: семантика + OTel + PromQL)           │
BF-S4-P05 (agent devnet N нод + batched пример)           │
BF-S4-P06 (web: playwright + escrow volumes + loopback) ─┘   BF-S4-P06 после BF-S4-P03
                                                             (объёмы эскроу — из indexer-строк)
BF-S4-P07 (agent_* честность полей + CI-покрытие) — независим
BF-S4-P08 (текстовая коррупция «cp]»/«etrics]» + config) — независим
BF-S4-P09 (процессный долг: ADR-гейт, трассировка КГ) — СТРОГО последним
```

**Порядок исполнения:** BF-S4-P08 (тривиальный, сразу) → BF-S4-P01..P07 (∥, кроме P06 после P03) → BF-S4-P09. Каждый закрывается отдельным коммитом формата `[BF-S4-PNN] <area>: <short description>`; после каждого — `cargo check --workspace`, `cargo test --workspace` (чанками), `cargo clippy --all-targets -- -D warnings` green; web-часть — `npm ci && npm test` в соответствующих каталогах.

---

## 2. Промпты-исправления

### BF-S4-P01. Explorer backend: eth_call-прокси + честность events + подключение indexer'а

**Цель:** закрыть единственный CRITICAL аудита и два MAJOR промпта S4-core-P05 (083584b): read-only `eth_call`-прокси отсутствует полностью и не раскрыт в FBP; `/api/v1/events` помечает неполный ответ как полный; event-индекс S4-core-P07 так и не подключён к explorer'у.

**Контекст:** `ROUTES` (`crates/strangecoin-api/src/explorer/mod.rs:45-54`) содержит только 8 GET-роутов; `handlers.rs` нигде не вызывает `ChainBackend::call`; FBP §6 (explorer_api.md) покрывает только ABI/verification — пробел не раскрыт (нарушение честности по прецеденту «honesty rule»). `/api/v1/events` при `from ≤ tip ≤ to` отдаёт только логи tip-блока (`tip_receipts()`, `backend.rs:291-292`), но выставляет `historical_available: true` (`handlers.rs:340-346, 395`) — логи блоков ниже tip молча пропущены. После коммита 083584b файлы explorer'а не менялись (`git log 083584b..HEAD -- crates/strangecoin-api/src/explorer` пуст) — деградация к indexer'у, оговорённая Задачей 4, не выполнена, хотя P07 (bb1cbc2) уже в теге.

**Задачи:**

1. Добавить `GET /api/v1/contracts/{addr}/call` (или `POST` c read-only семантикой — выбор зафиксировать в OpenAPI): прокси к read-only VM-пути `eth_call` (reuse `src/blockchain/rpc_backend.rs`), bounded calldata, timeout; в `explorer_api.yaml` + sync-тест.
2. `/api/v1/events`: при неполном диапазоне — честный `truncated: true` + `available_from: <height>` (вычисляется из indexer-курсора при наличии, иначе из высоты tip); запрет комбинации «historical_available: true» при tip-only-выдаче.
3. Подключить indexer: при живом indexer'е (S4-core-P07) events-эндпоинт читает логи из индекса (включая историю ниже tip), деградация к tip-receipts — только при отсутствии indexer'а, с явным флагом `source: "tip-only"`.
4. Address-search: префикс-«hit» для несуществующих адресов (`handlers.rs:448-455`) — заменить на валидацию существования (nonce/balance lookup) либо убрать `hit` и вернуть `unknown-address`; обновить FBP-1.
5. Контракт-view: ABI/verification-статус `null/false` (FBP-3) — оставить честным, но добавить поле `verification: "unavailable"` вместо `null` (единая схема ответа).
6. Тесты: eth_call-прокси golden; events-truncated; events с indexer (исторический диапазон ниже tip); поиск несуществующего адреса.

**Артефакты:**
- `crates/strangecoin-api/src/explorer/{mod,handlers,backend}.rs`, `docs/spec/explorer_api.{md,yaml}`, `tests/explorer_*.rs`

**КГ:**
- [ ] `eth_call`-прокси отвечает read-only VM-результатом (golden-тест); write-варианты — 405
- [ ] Ни один ответ events не помечает неполные данные как полные (тест на диапазон ниже tip)
- [ ] При живом indexer'е исторические события доступны (e2e)
- [ ] FBP-записи обновлены (eth_call больше не «отсутствует»)
- [ ] `cargo test --workspace` green, clippy -D warnings green
- [ ] Коммит `[BF-S4-P01] explorer: eth_call proxy + events honesty + indexer wiring`

---

### BF-S4-P02. Faucet: работоспособность за reverse proxy + реальная captcha-проверка

**Цель:** устранить два MAJOR S4-core-P06 (e1431ac): лимит «1 req/IP/day» вырождается за reverse proxy, а серверная captcha-проверка не работает out-of-the-box.

**Контекст:** `ClientIP` берёт только TCP-peer (`src/faucet/api.rs:36-49, 172-174`), `X-Forwarded-For` не поддерживается (grep по `src/faucet` — 0); при этом listener обязан быть loopback (`config.rs:92-96`) и архитектура предполагает reverse-proxy с TLS. Итог: все внешние клиенты делят один бакет `127.0.0.1` — **1 запрос в день на весь сервис**. `Captcha::Remote` постит `{secret, response}` только на loopback URL (`captcha.rs:36`); `https://hcaptcha.com/siteverify` прямо отвергается (`config.rs:214-217`) — без самодельного прокси оператора капча неработоспособна, FBP-1 это признаёт.

**Задачи:**

1. IP-извлечение: опция `[faucet] trusted_proxy_headers` (default off): при включении — `X-Forwarded-For` (первый non-trusted hop) с валидацией списка trusted-proxy CIDR; off — текущее поведение + `warn` при loopback-peer, если включён внешний режим. Abuse-замечание в docs/spec/faucet.md (спуфинг заголовков при неправильной настройке — на операторе).
2. Captcha: разрешить прямой `https://hcaptcha.com/siteverify` / `https://challenges.cloudflare.com/turnstile/v0/siteverify` (пин TLS через rustls; выбор провайдера — enum в config); loopback-URL остаётся как dev-режим с явным `captcha_required=false`-стилем пометки. Timeout + bounded body.
3. Тесты: XFF-парсинг (single/multi-hop, private-range spoof reject), rate limit считается по реальному IP за прокси (2 разных клиента → 2 разных бакета), captcha remote mock 200/400, loopback-URL dev-режим помечен.
4. docs/spec/faucet.md: раздел «Deployment behind reverse proxy» (схема заголовков, trusted CIDR, TLS-терминация).

**Артефакты:**
- `src/faucet/{api,captcha,config}.rs`, `docs/spec/faucet.md`, `tests/faucet.rs`

**КГ:**
- [ ] «1 req/IP/day» работает за прокси по реальным IP (тест 2 клиентов)
- [ ] Прямой hCaptcha/Turnstile endpoint валиден (mock 200/400) без прокси оператора
- [ ] Spoofed XFF от untrusted — игнорируется (тест)
- [ ] Коммит `[BF-S4-P02] faucet: trusted-proxy IP extraction + real captcha endpoints`

---

### BF-S4-P03. Indexer: custom subgraphs end-to-end или честное удаление

**Цель:** закрыть MAJOR S4-core-P07 (bb1cbc2): custom subgraphs — мёртвый код, а `docs/spec/indexer.md` §6 завышает («Mapping results are stored … and can be queried by entity»).

**Контекст:** `SubgraphMappingFile::transform` вызывается только в собственных тестах subgraph.rs; в `IndexerService::collect_block_ops` (`service.rs:189-312`) mapping не применяется, конфиг-ключа загрузки TOML нет, `IndexerStore::subgraph_entities` (`store.rs:145`) не имеет вызовов, GraphQL QueryRoot не отдаёт сущности. Спека Задача 4 обещала декларативный mapping «contract address → event → entity transform» с минимальным интерпретатором.

**Задачи:**

1. Реализовать конвейер: `[indexer] subgraph_mappings = ["path/to/*.toml"]` → загрузка на старте (валидация: unknown contract, unknown event, transform-типы whitelist) → применение в `collect_block_ops` → запись в `SubgraphEntity` namespace → GraphQL-поле `subgraphEntities(mapping, type, filter, first)` с height-cursor.
2. Интерпретатор — только whitelist-трансформы (set/inc/dec/copyFromEvent/copyFromTx) — без произвольного кода (safety, как в спеке).
3. Reorg: subgraph-сущности откатываются тем же Phase A/B батчем (reuse `delete_height_ops`), idempotent reindex — тест.
4. Альтернатива (если конвейер не влезает в один атомарный коммит): удалить mapping-парсер и `subgraph_entities` целиком, перенести пункт в BACKLOG §5 Stage 5+ с FBP; `docs/spec/indexer.md` §6 переписать под фактическое состояние. Выбор зафиксировать в коммите.
5. Тесты: golden (TOML → сущности по 2 контрактам), reorg-rollback сущностей, GraphQL snapshot.

**Артефакты:**
- `crates/strangecoin-indexer/src/{subgraph,service,store,schema}.rs`, `docs/spec/indexer.md`, `tests/indexer.rs`

**КГ:**
- [ ] Либо конвейер работает end-to-end (TOML → ingest → GraphQL), либо код удалён и spec не завышает
- [ ] Reorg откатывает subgraph-сущности (тест)
- [ ] Whitelist-трансформы только; произвольный код — typed reject (тест)
- [ ] Коммит `[BF-S4-P03] indexer: subgraph mappings end-to-end (or honest removal)`

---

### BF-S4-P04. Metrics: реальная семантика метрик + OTel span-корреляция + рабочий дашборд

**Цель:** устранить два MAJOR и один MINOR S4-core-P08 (8678ecd): tip lag / faucet health / sync status — константные заглушки; OTel span-корреляция block-executor/sync/ACP-handler не инструментирована; dashboard.json содержит битый PromQL.

**Контекст:** `strangecoin_tip_lag_available` / `strangecoin_faucet_available` всегда 0 («Always 0: …», `src/metrics/mod.rs:299-308`); sync status = только счётчик `sync_rounds_total`. КГ «/metrics отдаёт перечисленный набор» выполнена формально (имена есть), семантика — нет; честно помечено в help-текстах и FBP-5/7 metrics.md, но `metrics.md` §4 при этом заявляет span-корреляцию, которой в коде нет (`info_span!` только в src/lib.rs и тесте). dashboard.json: `rate(strangecoin_blocks_applied_total])` и др. — закрывающая `]` без `[5m]` (панели «Blocks applied / rate», «RPC latency p99», «MCP / ACP request rate» не построятся в Grafana).

**Задачи:**

1. Реальные метрики: `tip_lag_blocks` = max(0, tip.height − local.height) по EventBus-событиям (без wall-clock в консенсус-пути — наблюдение в metrics-слое); `faucet_available` — health-check по факту (последний успешный submit/баланс hot-wallet из faucet-сервиса); `sync_status` — enum gauge (idle/bootstrapping/synced/stale) из sync_engine-состояния.
2. OTel: инструментировать `block_executor` (span на apply_block), `sync_engine` (span на раунд), `acp::handler` (span на сообщение) с trace_id-корреляцией; локальный ring оставить, OTLP-экспортер — опционально (config `[metrics] otlp_endpoint`), honest FBP если не успевает.
3. dashboard.json: исправить PromQL на `rate(...[5m])` во всех панелях; добавить переменные дашборда (job, instance); проверить в CI-джобе линтером PromQL (promtool или парсер-заглушка — выбор зафиксировать).
4. `docs/spec/metrics.md` §4 — привести к факту (либо после п.2 — утверждение становится истинным).
5. Тесты: tip_lag растёт при отставании (подмена события), sync_status переходы, faucet_available=0 при empty-wallet, span-наличие в ring (block/sync/acp), PromQL-линтер green в CI.

**Артефакты:**
- `src/metrics/mod.rs`, `src/{blockchain,acp}/…` span-обвязка, `tools/metrics/dashboard.json`, `docs/spec/metrics.md`, CI-джоба

**КГ:**
- [ ] Ни одна метрика не «Always 0» без причины; tip_lag/sync_status/faucet_available меняются при событиях (тесты)
- [ ] Спаны block-executor/sync/ACP присутствуют в ring с общей трассировкой (тест)
- [ ] dashboard.json валиден (PromQL-линтер в CI)
- [ ] Коммит `[BF-S4-P04] metrics: real tip-lag/sync/faucet semantics + otel spans + promql fix`

---

### BF-S4-P05. Agent devnet: N нод по-настоящему ИЛИ честная реклассификация + batched-tx пример

**Цель:** закрыть MAJOR AI-P05 (36de083): КГ «одна команда → N нод + фанды + ACP-bootstrap» не выполнена буквально — поднимается одна in-process regtest-цепь и N агент-идентичностей (`crates/strangecoin-cli/src/agent_devnet.rs:5-10`, FBP «multi-node P2P devnet is Stage 5+»). Плюс MINOR: обещанный batched-tx пример (Задача 5c: «пример показывает batched tx вместо sponsor») отсутствует — `examples/agent_cookbook.rs:28-30` показывает прямой перевод.

**Контекст:** honesty-цель достигнута отклонением (FBP задокументирован), но КГ-текст в `analytics/prompt-stage4.md:444` остаётся невыполненным — тот же класс расхождений, что в прецеденте AI-P04. Решение — либо довести до спеки, либо честно перенести в Stage 5+ BACKLOG и переписать КГ ретроспективно (прецедент FBP10: не оставлять «выполнено» там, где фактически «отложено»).

**Задачи:**

1. Вариант A (предпочтителен, если влезает в атомарный коммит): `cargo strangecoin agent devnet --nodes N` поднимает N узлов на 127.0.0.1:dynamic-портах (reuse `devnet_core` + `strangecoin-net` localhost-транспорт из `tests/snapshot_wire.rs`-паттерна), bootstrap-пир = узел 0, faucet-фанды N агент-кошельков, ACP-handshake между всеми парами; тест: N узлов синкаются (tip совпадает), 2 агента проводят ACP-сделку через разные узлы.
2. Вариант B: перенести multi-node в BACKLOG §5 Stage 5+ (research: P2P-мульти-нод в CLI); КГ AI-P05 в `prompt-stage4.md` пометить `[x] (FBP: single-node, перенесено в Stage 5+ — BACKLOG #…)`.
3. Batched-tx пример: добавить в `examples/agent_cookbook/` (rust + ts + python) сценарий (b′): single-signer batch из 3 вызовов через `agent_signAndSubmitBatch`/`core::batch`; cookbook README и `docs/agents/cookbook.md` — обновить.
4. Тесты: batched-пример исполняется (CI smoke или env-gated с причиной), devnet-вариант A — e2e на 3 узлах.

**Артефакты:**
- `crates/strangecoin-cli/src/agent_devnet.rs`, `examples/agent_cookbook/*`, `docs/spec/devnet.md`, BACKLOG (при варианте B)

**КГ:**
- [x] Вариант B — честный BACKLOG-перенос с переписанной КГ AI-P05
  (`analytics/BACKLOG.md` §5, строка "Multi-node P2P agent devnet in CLI";
  `analytics/prompt-stage4.md:444`; ADR-0028 Amendment F; `docs/spec/devnet.md` §9).
  N-нод P2P не заявлен как сделанный — причина: нет кросс-нодного ACP-пути,
  требуется изоляция storage/keystore/портов и конвергенция tip перед escrow.
- [x] Batched-tx пример (b′) существует и запускается: Rust in-process
  `cargo run -p strangecoin-sdk --example agent_cookbook` (3 `BatchEntry` →
  `core::batch::encode_execute` → общий `BatchExecutor` WAT → проверка трёх
  балансов), типизированные TS/Python-хелперы с детерминированными mock-тестами
  в CI; живые TS/Python-примеры env-gated с явной причиной.
- [x] Коммит `[BF-S4-P05] devnet: multi-node reclass + batched-tx cookbook example`

---

### BF-S4-P06. Web: несуществующий playwright-e2e, «суммарные объёмы» эскроу, loopback-хардкоды

**Цель:** закрыть MAJOR S4-ui-P01 (0b882de) и S4-ui-P02 (03ea87c) + MINOR-хвосты.

**Контекст:** ADR-0036:177-178 и `docs/spec/ui_web.md:113-114` ссылаются на «live-browser Playwright e2e is opt-in (`STRANGECOIN_WEB_E2E=1`)… See `tools/explorer/web/README.md`» — ни теста, ни env-var, ни README-раздела не существует (grep — только 2 док-строки). Escrow monitor: `tools/agent-console/src/pages/Escrow.tsx:85-88` безусловно рендерит `totalVolume: <Unavailable>`, при этом `docs/spec/agent_console.md:82` заявляет «Summary volumes are derived from the displayed records» — прямое противоречие док↔код. Loopback-хардкоды: `tools/agent-console/public/agent-console-config.json:2-4` шипит `127.0.0.1:8550/9002/8547`, `src/pages/McpCatalog.tsx:18` зашивает `http://127.0.0.1:9001/mcp` в SSE-сниппет. Batched-события не покрыты консольным e2e (`tests/agent_console_e2e.rs` асертит только ACP-кадры; batch-строки — лишь в `tests/indexer.rs:204`).

**Задачи:**

1. Playwright: реализовать opt-in харнесс (env `STRANGECOIN_WEB_E2E=1` + devnet из S4-core-P04): 2–3 smoke-сценария (overview + search + tx-страница); либо удалить упоминания из ADR-0036/ui_web.md и перенести в BACKLOG Stage 5+. Выбор зафиксировать.
2. Escrow volumes: считать из activity-строк на клиенте (sum по displayed records, как заявляет spec) — `totalVolume` + `byState` счётчики; при пустых данных — `0`, а не `Unavailable`.
3. Loopback: дефолты конфига консоли — пустые (как в explorer), McpCatalog-сниппет — из `explorer-config`/window-override; тест на отсутствие литералов `127.0.0.1` в prod-коде (grep-гейт, прецедент BF-P01 из stage3 не требуется — простой rg-тест).
4. Консольный e2e: добавить batched-тx сценарий (2 batch-вызова → строки в feed с kind=batch).
5. Тесты: объёмы ( golden по fixture через component-тест), e2e batch-события, grep-гейт loopback; axe — регрессия не ломается.

**Артефакты:**
- `tools/agent-console/src/pages/Escrow.tsx`, `tools/agent-console/public/*.json`, `tools/explorer/web/` (playwright или чистка доков), `docs/spec/{agent_console,ui_web}.md`, ADR-0036 (при чистке)

**КГ:**
- [ ] Ни один документ не ссылается на несуществующий артефакт (grep по `Playwright`/`STRANGECOIN_WEB_E2E`)
- [ ] `totalVolume`/`byState` считаются из записей (component-тест), doc↔код совпадают
- [ ] 0 loopback-литералов в prod-пути web-консоли (grep-гейт)
- [ ] Консольный e2e покрывает batch-события
- [ ] Коммит `[BF-S4-P06] web: playwright decision + escrow volumes + loopback cleanup`

---

### BF-S4-P07. agent_*: честность полей ответов + CI-покрытие e2e + шире fixture-гейт

**Цель:** закрыть MINOR-кластер AI-P06 (2423ffa) и AI-P09 (6e59596), риски которых остаются в теге.

**Контекст:** `agent_getActivity` всегда возвращает `has_more: false`, `total_count = len` (`crates/strangecoin-api/src/methods.rs:685-689`) — пагинация ответа фиктивна, даже когда строк больше limit; `agent_getBalance` всегда `pending: "0", pending_available: false` (`methods.rs:713-714`). «Grep-гейт» реализован как тест `agent_methods_contain_no_hardcoded_fixtures` (`tests/agent_rpc.rs:276-302`) — проверяет только 7 конкретных литералов, а THREAT_MODEL V-53 называет его «source-gate hardcoded-fixtures» (завышение). КГ-e2e «session→batch→block→indexer→getActivity» закрыт тестом, который не запускается в CI (feature `indexer` не включается для `--test agent_rpc`, ci.yml:257). Cookbook-smoke в CI подменяет реальные примеры прокси-скриптами с mock-транспортом (ci.yml:311-313) — «минимум 2 исполняются» выполнено по духу, не по букве.

**Задачи:**

1. Поля ответов: `has_more`/`total_count` — реальный подсчёт по индексу (limit+1 probe); `pending`/`pending_available` — из mempool-запроса (mempool CF) либо честное поле `"unsupported_until_stage_5"` (выбор зафиксировать в ADR-0028 Am.C; запрет — фиктивные значения без пометки).
2. CI: включить `--features indexer` для `--test agent_rpc` (или отдельная джоба) — e2e КГ AI-P06 должен гоняться в CI, а не только локально.
3. Fixture-гейт: расширить тест до структурной проверки (отсутствие JSON-литералов в production-ветках `methods.rs` — серч по `serde_json::json!` вне `#[cfg(test)]`) ИЛИ переименовать в THREAT_MODEL V-53 с формулировкой «literal-blocklist» (без слова «source-gate»).
4. Cookbook-smoke: запускать сами примеры (a)/(b) против поднимаемого in-process узла (devnet_core) вместо mock-прокси; env-gated только для внешних зависимостей (network) с причиной.
5. Тесты: has_more при переполнении limit; pending из mempool; CI-джоба agent_rpc+indexer green; cookbook smoke на живом узле.

**Артефакты:**
- `crates/strangecoin-api/src/methods.rs`, `tests/agent_rpc.rs`, `.github/workflows/ci.yml`, THREAT_MODEL V-53, `docs/agents/cookbook.md`

**КГ:**
- [x] Ни одно поле live-ответа не фиктивно — `has_more`/`total_count` из
  `limit+1`-пробы и `ActivityIndex::count`, `pending` из mempool-адаптера либо
  `pending: null` + `pending_note: "unsupported_until_stage_5"`; тесты
  `crates/strangecoin-api/tests/integration.rs` (2 новых) + `tests/agent_rpc.rs`
  (mempool + e2e-ассерты)
- [x] e2e agent_rpc(indexer) выполняется в CI — `--test agent_rpc` добавлен в
  шаг `cargo test --features indexer` (`.github/workflows/ci.yml:255-259`)
- [x] THREAT_MODEL не завышает механику гейта — V-53 → «literal-blocklist» в
  `docs/security/THREAT_MODEL.md` и `docs/stage4/THREAT_MODEL_STAGE4.md`
- [x] Cookbook CI запускает реальные Python/TS-примеры (a) через
  `tests/cookbook_live_smoke.rs` вместо mock-транспорта; TS-нога — CI-only
  (на хосте нет Node.js/`dist`, FBP в `docs/agents/cookbook.md`)
- [x] `cargo check --workspace`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --all -- --check` green; авторитетные тест-чанки green
  (`strangecoin-api` 82, `agent_rpc`+indexer 5, `cookbook_live_smoke` 1).
  Полный `cargo test --workspace` локально **не завершён** — ABORTED_LINK_BUDGET:
  gcc-link тест-бинарей падал после kill харнессом (прецедент S4-VER-P02 §3.2),
  CI-прогон неверифицируем с хоста (FBP10).
- [x] Коммит `[BF-S4-P07] api: honest response fields + CI e2e coverage + wider fixture gate`

---

### BF-S4-P08. Текстовая коррупция «cp]»/«etrics]» + остаточный `leveldb` в config

**Цель:** устранить систематическую порчу строк «`[mcp]`» → «`cp]`» и «`[metrics]`» → «`etrics]`» в коде и доках + вводящие в заблуждение остатки leveldb-именования.

**Контекст:** подтверждено grep'ом: `crates/strangecoin-mcp/src/{lib.rs:553, limits.rs:57, tools/subscribe_events.rs:27,76}`, `src/lib.rs:1595`, `src/cli/mcp_stdio.rs:13`, `docs/ops/README.md:49`, `docs/ADR/0029-mcp-server.md:265`, `docs/agents/cookbook.md:25`, THREAT_MODEL V-MCP-02 — пользовательские ошибки и доки показывают «cp] max_page» и «cp] enabled». Похоже на съеденный префикс «`[m`» при генерации (та же природа, что «etrics]» в `docs/ops/README.md`/Changelog, замеченная в S4-res-P04). `config.toml:58` — `[storage] path = "./data/leveldb"` (имя пути, а не зависимость) — вводит в заблуждение после закрытия окна миграции; `Cargo.toml:63` упоминает rusty-leveldb в комментарии.

**Задачи:**

1. Пройти все вхождения `rg "\bcp\]"` и `rg "etrics\]"` в репо (код + доки + cookbook + THREAT_MODEL); исправить на `[mcp]`/`[metrics]`; добавить CI-гейт `rg -n "\bcp\]|etrics\]" --glob '!target'` → fail (простой lint-скрипт в ci.yml).
2. `config.toml`: default `path = "./data/rocksdb"` (миграция не требуется — имя новое, но свежие установки не должны создавать каталог «leveldb»); обновить `docs/ops/README.md` и Changelog-заметку (user-facing rename).
3. Убрать комментарий про rusty-leveldb из `Cargo.toml:63` (окно миграции закрыто в S4-res-P04).
4. Тесты: существующие тесты на сообщения об ошибках MCP обновить (ожидают «cp]»); CI-гейт green.

**Артефакты:**
- Затронутые файлы по `rg`; `.github/workflows/ci.yml` (lint-гейт); `config.toml`; Changelog 4.0.x-заметка

**КГ:**
- [ ] `rg "\bcp\]|etrics\]"` — 0 вхождений; CI-гейт не даёт регресса
- [ ] Свежая установка пишет в `./data/rocksdb` (тест/смоук)
- [ ] Коммит `[BF-S4-P08] fix: [mcp]/[metrics] string corruption + config path rename`

---

### BF-S4-P09. Процессный долг: «ADR до кода», трассировка КГ, сводные заявления

**Цель:** закрыть системный MAJOR-дефект аудита: гейт §3 #2 «ADR/аменда ДО кода» исполнен «в одном коммите с кодом» во всех пяти случаях, при этом BACKLOG и тексты амендов заявляют «перед кодом», а STAGE4_SUMMARY §Parallelism (`docs/stage4/STAGE4_SUMMARY.md:81`) утверждает «Все гейты соблюдены». Также: КГ-чекбоксы S4-res-P03/P04 в `analytics/prompt-stage4.md:738-742, 764-769` остались `[ ]` при фактически закрытых промптах и стоящем теге (разрыв трассировки; прецедент — ретро §8.1 «done — только через тег»).

**Контекст:** git-история: ADR-0036 + 46 файлов explorer SPA — один коммит 0b882de (датировка «Accepted 2026-12-06» — внутренний текст); ADR-0026 Amendment B — внутри 9f09c24; ADR-0024 Am.D — внутри fa44be7, Am.E — внутри 592d886; ADR-0030 Am.A (AI-P08) — в 79e1168. BACKLOG.md:58 «Amendment B перед кодом» и текст аменда D «fixes the wire semantics before code lands» опровергаются историей. Содержательно аменды полные и соответствуют реализации — дефект процессный, не функциональный; но прецедент S3 (BF-S3-P06 «tag hygiene») требует, чтобы документация не утверждала того, чего нет в истории.

**Задачи:**

1. STAGE4_SUMMARY.md §Parallelism: заменить «Все гейты соблюдены» на честную формулировку: гейт #2 исполнен в режиме «same-commit ADR+code» для ADR-0036/0026Am.B/0024Am.D+E/0030Am.A (перечислить), функциональная полнота амендов подтверждена ретро-ревью; урок в ретро-stage4: для Stage 5 — обязательный отдельный коммит аменды ДО кодового.
2. BACKLOG.md и тексты амендов (0026 Am.B, 0024 Am.D): убрать/исправить формулировки «перед кодом» → «в том же атомарном коммите, семантика согласована до реализации» (или оставить как есть с явной пометкой отклонения — выбор зафиксировать, главное — убрать ложное утверждение).
3. `analytics/prompt-stage4.md`: отметить `[x]` КГ S4-res-P03 (738-742) и S4-res-P04 (764-769) с указанием коммитов 592d886/af876d9+8a8eaeb (документация плана должна соответствовать факту; прецедент — S4-res-P01/P02, чьи КГ уже отмечены).
4. `docs/stage4/STAGE4_SUMMARY.md` §6 (FBP): добавить пункт «ADR-before-code executed as same-commit» в перечень отклонений (сейчас там только gate #4-оговорка AI-P08→AI-P05).
5. Ретро-заметка: `analytics/retro-stage4.md` (создать по прецеденту retro-stage0.md) — зафиксировать урок: amendment-first проверяется `git log --follow docs/ADR/…` до первого кодового коммита; включить в чек-лист S4-VER-P01 будущего стейджа.

**Артефакты:**
- `docs/stage4/STAGE4_SUMMARY.md`, `analytics/BACKLOG.md`, `docs/ADR/{0024,0026,0030,0036}*.md`, `analytics/prompt-stage4.md`, `analytics/retro-stage4.md`

**КГ:**
- [ ] Ни один документ не утверждает «перед кодом»/«Все гейты соблюдены» вопреки git-истории
- [ ] КГ res-P03/P04 отмечены с коммитами; план-файл соответствует факту тега
- [ ] Урок зафиксирован в ретро и переносится в чек-лист верификации Stage 5
- [ ] Коммит `[BF-S4-P09] docs: process debt — ADR gate honesty + KГ traceability + retro`

---

## 3. Реестр MINOR-отклонений вне промптов (кандидаты в BACKLOG §5 / Stage 5+)

Не требуют отдельных BF-промптов (малый размер / не влияют на честность API); фиксируются как backlog-строки или закрываются попутно в BF-S4-P01..P09:

| # | Промпт | Отклонение | Действие |
|---|--------|------------|----------|
| 1 | S4-core-P01 | `eth_getLogs` tip-only (без исторических диапазонов) | BACKLOG Stage 5 (нужен logs-индекс; частично закроется BF-S4-P01 §3) |
| 2 | S4-core-P01 | Нет RPC-теста невалидной подписи (только malformed hex) | Попутно в BF-S4-P01 (тест-кейс) |
| 3 | S4-core-P01 | Wiring в `src/lib.rs::run_async`, а не `src/main.rs` (косметика) | Не исправлять (зафиксировать FBP) |
| 4 | S4-core-P02 | Нет log-capture-теста «мнемоника не в логах» | BACKLOG: tracing-capture тест |
| 5 | S4-core-P03 | `examples/sdk_*` отсутствует (единственный невыполненный пункт Артефактов Stage 4) | BACKLOG Stage 5 или в BF-S4-P05 вместе с cookbook |
| 6 | S4-core-P03 | `fuzz` — обёртка без cargo-fuzz на хосте (honest FBP-5) | Оставить (задокументировано) |
| 7 | S4-core-P04 | Нет авто-майна по tx (только RPC-путь) | BACKLOG: `--automine` опция |
| 8 | S4-core-P04 | Ретаргет фиксируется craft-путём, а не genesis-параметром | Оставить (эффект идентичен; FBP) |
| 9 | S4-core-P07 | Sponsor-tx: no-row вместо stub-маркера | Оставить (честнее спеки) |
| 10 | S4-core-P07 | GraphQL SDL не опубликована отдельным файлом | BACKLOG: `docs/spec/indexer_schema.graphql` |
| 11 | AI-P06 | Двухшаговый getSession, fee=0 — уже в ADR-0028 Am.C | Оставить |
| 12 | AI-P07 | `call_contract` state-changing режим не реализован (V-MCP-01 residual) | BACKLOG Stage 5 (тот же seam) |
| 13 | AI-P07 | mcp-cli round-trip env-gated (FBP задокументирован) | Оставить |
| 14 | AI-P08 | WAT-единый-источник вместо Rust→WASM (FBP Am.A п.4) | BACKLOG Stage 5: wasm32-toolchain в CI |
| 15 | AI-P08 | `--deploy-escrow` вместо genesis-option (FBP devnet.md) | Оставить |
| 16 | AI-P08 | Без собственного rate limit settlement-путей (reuse transport-бакетов) | Оставить (Am.A) |
| 17 | S4-res-P01 | Commitment-first: полная verify — после загрузки (капы ограничивают) | Оставить (Am.B) |
| 18 | S4-res-P01 | Oversize total_len без peer-penalty | Попутно: одна строка в `snapshot/client.rs:97-99` |
| 19 | S4-res-P02 | `verify_incoming_block_with_witness` не в wire-пути (именной пункт Задачи 2) | Оставить (функционально эквивалентно) |
| 20 | S4-res-P03 | Differential-корпус из 4 кейсов (не весь VM-корпус Stage 1.5) | BACKLOG Stage 5: расширение корпуса |
| 21 | S4-res-P04 | «Stub ExecStart» — CI-приём с placeholder-бинарником | Оставить (легитимно; ci.yml:664-672) |
| 22 | S4-VER-P02 | `cargo test --workspace` прерван линк-бюджетом (ABORTED_LINK_BUDGET, FBP §3.2) | Оставить (authoritative — S4-VER-P01 прогон) |

---

## 4. Что НЕ входит в эти исправления (anti-goals)

- Не трогать консенсусные правила и инварианты 30/30 (`docs/stage4/INVARIANTS_ENFORCED.md`) — все BF-промпты работают в API/UI/ops-слоях; любое исключение — только через SCIP.
- Не поднимать версии crate'ов и не переименовывать публичные config-ключи `[rpc]/[metrics]/[mcp]` (кроме user-facing пути данных в BF-S4-P08 — с Changelog-заметкой).
- Не «достраивать» Stage 5-scope: paymaster/AA/EIP-1559, multi-node P2P devnet (если не выбран вариант A в BF-S4-P05), state-changing `call_contract`, исторические logs-индексы — только через BACKLOG §5 с честными статусами.
- Honesty rule сохраняется: любое новое поле/метрика — либо реальное, либо типизированно помеченное; `println!` запрещён; пины не меняются.

---

## 5. Связь с другими документами

- `analytics/prompt-stage4.md` §0 (контекст), §3 (гейты) — база для каждого BF-промпта.
- `docs/stage4/STAGE4_SUMMARY.md` §5-6 (FBP-реестр) — дополняется BF-S4-P09.
- `analytics/BACKLOG.md` §5 — приёмник переносов из §3 этого файла.
- `analytics/BUGFIXES-stage3.md` — формат-прецедент; `docs/stage3/STAGE3_SUMMARY.md` §7.1 — прецедент release-верификации.

---

*План: 9 промптов-исправлений BF-S4-P01..P09 (7 кодовых + 1 текстовый + 1 процессный). Каждый — атомарный коммит с ID. Порядок — §1. После закрытия всех: точечная ревизия DoD-строк STAGE4_SUMMARY (без пере-тега v4.0.0-stage4 — тег авторитетен; изменения идут в Changelog 4.0.x).*
