# BUGFIXES-stage5.md — Попромптная проверка Stage 5 и список фиксов

**Документ**: `analytics/BUGFIXES-stage5.md` (рядом с `analytics/prompt-stage5.md`)
**Status**: Draft — готов к выполнению (багфиксы выполнять по порядку приоритетов §3)
**Date**: 2026-12-27
**Precondition**: тег `v5.0.0-stage5` (annotated, коммит `befd9f9`)
**Метод проверки**: полный клон репозитория; хронология коммитов (amendment-first), чтение кода всех консенсусных модулей (`core::governance/scip.rs`, `core::economics/{emission,fee_market,staking}.rs`, `core::mempool/{encrypted,userop}.rs`, `core::aa.rs`), RPC-диспетчеров (`api::{sc,eth,methods}`), MCP-тулов/ресурсов, net-протокола (ACP relay), CLI, UI-экранов, docs/stage5; трековая верификация MCP/ACP/UI; перекрёстная сверка grep-гейтов (`FEE_SC_PER_GAS`, `-32601`, `scip`, `deadline_height`, `pos_active`).

---

## 0. Резюме

Stage 5 реализован добротно: все 16 промптов имеют коммиты, amendment-first соблюдён (docs-коммит строго до кодового в 14/14 случаях + честный FBP-1 по `a2cc628`), DoD 11/11 закрыт с задокументированными FBP, инварианты #31..#35 имеют evidence, `FEE_SC_PER_GAS` удалён, `-32601`-stub `agent_sponsorTx` заменён живым путём, `sc_getValidatorSet` честный (`pos_active: false`), тег `v5.0.0-stage5` annotated и стоит на VER-P02-коммите.

Однако **попромптная проверка кода нашла 6 реальных багов (1 функциональный в консенсус-видимой оценке, 2 в RPC-контрактах, 2 в UI/i18n, 1 в ACP-семантике), 4 пробела в тестовом покрытии и несколько PARTIAL-отклонений от буквы промптов**, которые не попали в FBP-списки `docs/stage5/`. Ни один из них не ревизует консенсусные правила, но три (BF-S5-001/002/006) влияют на экономические решения агентов и должны быть исправлены до Stage 6.

| Приоритет | ID | Суть |
|---|---|---|
| P0 | BF-S5-001 | `agent_estimateTaskCost` для `transfer` возвращает `gas_units = 0` → `fee_sc = 0`, хотя консенсус берёт 21 000 газа |
| P0 | BF-S5-002 | MCP `fee_history`: `gasUsedRatio = "0.10000"` на полном блоке (должно быть 1.0) |
| P0 | BF-S5-006 | ACP `fee_quote.deadline_height` нигде не enforced — «срок оферты» фиктивен |
| P1 | BF-S5-003 | MCP `fee_history` пропускает отсутствующие блоки → рассинхрон массивов с `[oldestBlock..newest]` |
| P1 | BF-S5-004 | Explorer FeesPage: `oldest_block` показан под лейблом «Tip» |
| P1 | BF-S5-007 | Multi-node тест синхронизируется `sleep(150ms)` — нарушение детерминизма-политики проекта |
| P2 | BF-S5-005, 008, 009, 010, 011, 012, 013 | i18n, grep-гейт «0 stubs», mcp-cli тест, косметика, пробелы e2e |

---

## 1. Сводка по промптам (16/16)

| Промпт | Коммиты (docs → code) | Вердикт | Найденные проблемы |
|---|---|---|---|
| S5-core-P01 SCIP signaling + registry | `f1a1625` → `1f33ed8` | ✅ РЕАЛИЗОВАН | — |
| S5-core-P02 Tail emission activation | `09b25a7` → `93401d0` | ✅ РЕАЛИЗОВАН | — |
| S5-core-P03 EIP-1559 | `3fde5c0` → `257f597`, `8719c3b` | ✅ РЕАЛИЗОВАН | BF-S5-001 (наследие `estimateTaskCost`) |
| S5-core-P04 Threshold mempool | `dad6d5c` → `a2cc628` | ✅ РЕАЛИЗОВАН | FBP-1 (ADR в кодовом коммите) — задокументирован |
| S5-core-P05 AA: UserOp/EntryPoint/Bundler | `b7f1021` → `983db15`, `ba112b2` | ✅ РЕАЛИЗОВАН | — |
| S5-core-P06 Paymaster + sponsorTx | `62e8596` → `bc3b397`, `ccb5fd8` | ✅ РЕАЛИЗОВАН | BF-S5-001, BF-S5-011 (escrow_cost — прокси) |
| S5-core-P07 Staking placeholder | `c664406` → `4f4de62`, `ded6ebb`, `0e449df` | ✅ РЕАЛИЗОВАН | — |
| S5-mcp-P01 Economy toolset | `9d41887` → `bdce7cc`, `45b1bef` | ✅ РЕАЛИЗОВАН | BF-S5-002, BF-S5-003, BF-S5-009 |
| S5-mcp-P02 Spec upgrade + подписки | `8f7d430` → `dcf1095`, `404e40e`, `9b9da94`, `21b99fe` | ✅ РЕАЛИЗОВАН | — |
| S5-acp-P01 Gossip relay | `d95281a` → `8b382b9` | ✅ РЕАЛИЗОВАН | BF-S5-012 (квирк capability), PARTIAL: SDK auto-discovery |
| S5-acp-P02 Fee-aware ACP + multi-node devnet | `e45a38c` → `f2d1c96` | ⚠️ PARTIAL | BF-S5-006 (deadline не enforced), BF-S5-007 (sleep), BF-S5-011, PARTIAL: sponsored settlement |
| S5-ui-P01 Fee market UX | `8e51577` → `9c310be` | ✅ РЕАЛИЗОВАН | BF-S5-004, BF-S5-005, BF-S5-013 (e2e на активном рынке) |
| S5-ui-P02 AA UX | `75d4e63` → `8bd7bc7` | ✅ РЕАЛИЗОВАН | BF-S5-008 (literal «stub»), paymaster в AA-экране, не в settings |
| S5-ui-P03 Mobile strategy + a11y | `319d523` → `03fcba5` | ✅ РЕАЛИЗОВАН | — (Tauri skeleton честно опущен: решение ADR-0033 без wrapper) |
| S5-VER-P01 Инварианты/threat model | `2050544` | ✅ РЕАЛИЗОВАН | — |
| S5-VER-P02 DoD/Changelog/тег | `befd9f9` (тег annotated) | ✅ РЕАЛИЗОВАН | — |

Гейты §3: #1 precondition подтверждён; #2 amendment-first — 14/14 + FBP-1; #3 P01→P02..P05 — соблюдён (хронология `git log --reverse`); #4 межтрековые зависимости — соблюдены; #5 VER-P01 после всех, VER-P02 после VER-P01 — соблюдены; #6 тег после DoD — соблюдён.

---

## 2. Багфиксы (обязательные)

### BF-S5-001 (P0) — `agent_estimateTaskCost`: transfer оценивается в 0 газа

**Где**: `crates/strangecoin-api/src/methods.rs` (~строка 800, ветка `match kind`).

**Что не так**:
```rust
let gas_units = match kind {
    "transfer" => 0u64,
    ...
```
Консенсус списывает за перевод фиксированные `TRANSFER_GAS_COST = 21_000` газа (`core::economics::fee_market::{tx_gas_cost, tx_gas_limit}` — так transfer-only трафик двигает base fee и платит реальную комиссию, решение ADR-0039). Оценка `agent_estimateTaskCost(type: "transfer")` возвращает `gas_units = 0` → `fee_sc = 0` → `total_sc = amount + 0 + escrow`. Агент, планирующий бюджет задачи, недооценивает стоимость перевода на `21_000 × (base_fee + tip)` атомиков на каждую транзакцию. Parity-тесты не ловят это, потому что сравнивают **unit price** (base/tip), а не итоговую `fee_sc`.

**Фикс**:
```rust
"transfer" => strangecoin_core::economics::fee_market::TRANSFER_GAS_COST,
```
Дополнительно: extend parity-тест (`tests/mcp_server.rs::agent_estimate_task_cost_parity_with_mcp_estimate_fee`) случаем `type: "transfer"` с проверкой `fee_sc == TRANSFER_GAS_COST × unit_price`.

**Почему P0**: оценка идёт в `fee_quote` ACP_NEGOTIATE (S5-acp-P02) и в cookbook-флоу агентов — экономические решения принимаются по заниженной цене. Honest-комментарий в коде («the quote is a real EIP-1559 price») в этом случае неверен — price реальный, а gas-часть fabricated.

---

### BF-S5-002 (P0) — MCP `fee_history`: `gasUsedRatio` на полном блоке = `"0.10000"`

**Где**: `crates/strangecoin-mcp/src/tools/fee_history.rs` (~строки 99–101).

**Что не так**:
```rust
let bps = (gas.saturating_mul(10_000) / BLOCK_GAS_LIMIT.max(1)).min(10_000);
ratios.push(format!("0.{bps:04}"));
```
Форматная строка `0.{bps:04}` корректна только при `bps < 10_000`: полный блок (`gas_used == BLOCK_GAS_LIMIT`, `bps == 10_000`) даёт строку `"0.10000"`, которая парсится как **0.1**, а не **1.0**. Клиенты (ethers/viem/LLM-агент) читают заниженный gasUsedRatio ровно в том сценарии, для которого он важнее всего — перегрузка сети и рост base fee. Зеркало в `eth_feeHistory` (`crates/strangecoin-api/src/eth.rs`) надо проверить на тот же паттерн — если там та же формула, фикс синхронный.

**Фикс** (integer-форматирование без float — по политике детерминизма):
```rust
// ratio = gas / LIMIT как строка "0.dddd" / "1.0000"
let ratio_str = if gas >= BLOCK_GAS_LIMIT {
    "1.0000".to_string()
} else {
    format!("0.{}", format!("{:04}", bps)) // bps < 10_000 → 4 знака ровно
};
ratios.push(ratio_str);
```
Плюс golden-вектор на полный блок (`gas_used == BLOCK_GAS_LIMIT`) в determinism-тесте.

**Почему P0**: контракт данных нарушен в граничном случае, который используется пресетами UI (`fee.rs` percentiles) и пресетами explorer.

---

### BF-S5-003 (P1) — MCP `fee_history`: пропуски высот рассинхронизируют массивы

**Где**: `crates/strangecoin-mcp/src/tools/fee_history.rs` (~строки 88–91): `None => continue` при отсутствующем блоке.

**Что не так**: контракт ответа — массивы `baseFeePerGas / gasUsedRatio / reward` параллельны диапазону `[oldestBlock..=newest]` (one row per height). При `continue` длина массивов становится меньше `newest − oldest + 1`, и клиент, индексирующий по позиции, читает чужие высоты. RPC-зеркало в `eth.rs` следует сверить — если там та же логика `continue`, баг двойной.

**Фикс**: для отсутствующего блока пушить нулевую строку (`base_fee = 0`, ratio `"0.0000"`, rewards нулевые) с сохранением длины диапазона — либо пересчитывать `oldestBlock` по фактически присутствующим блокам и честно это задокументировать в `docs/spec/mcp_server.md`. Первый вариант предпочтительнее: сохраняет контракт.

---

### BF-S5-004 (P1) — Explorer FeesPage: `oldest_block` подписан «Tip»

**Где**: `tools/explorer/web/src/pages/FeesPage.tsx:33`:
```tsx
<Field label={t('overview.tip')} value={data.oldest_block ?? null} />
```
**Что не так**: поле «старейший блок окна fee history» отображается под лейблом `overview.tip` («Tip»). Пользователь читает высоту блока как размер чаевых майнеру.

**Фикс**: новый i18n-ключ `fee.oldestBlock` («Oldest block» / «Старейший блок» / «最旧区块») в `assets/design/i18n/{en,ru,zh}/explorer.ftl`, лейбл заменить на `t('fee.oldestBlock')`. Генерация каталогов — через `gen_i18n.py` (паритет en/ru/zh обязателен гейтом).

---

### BF-S5-005 (P2) — zh-перевод: «tip» искажён как «顶»

**Где**: `crates/strangecoin-ui/locales/zh/main.ftl` (ключ `tx-detail-fee-unavailable`): «费用拆分不可用（无区块**顶**收据）» — «顶» это «верхушка», а не майнерский tip; правильный термин для fee-tip в блокчейн-контексте — «小费» (или «小费/优先费»).

**Фикс**: заменить перевод ключа; прогнать `gen_i18n.py --check`; добавить глоссарий-строку в i18n-конвенцию проекта, чтобы «tip (fee)» стабильно переводился «小费».

---

### BF-S5-006 (P0) — ACP `fee_quote.deadline_height` не enforced

**Где**: поле есть в wire (`crates/strangecoin-net/src/protocol/acp.rs:158–185`), генерируется в `agent_estimateTaskCost` (`methods.rs:923`, TTL = 64 блока) — но `AcpHandler` (`crates/strangecoin-net/src/acp/handler.rs`) использует из `AcpQuote.fee_quote` только `amount_sc` (проверка TASK); `deadline_height` нигде не сверяется с tip height.

**Что не так**: промпт S5-acp-P02 прямо требует «`fee_quote` с deadline-height (срок оферты — height-based, determinism)». Сейчас истекшая (или заранее заниженная) оферта принимается на любой высоте: поле advisory-only. Это позволяет ATTACKER-паттерн: оферта с выгодным `base_fee` из старого блока принимается спустя тысячи блоков; инвариант детерминизма «таймауты height-based» формально есть, но семантики истечения нет.

**Фикс**:
1. В `AcpHandler` на admission NEGOTIATE/TASK: если `fee_quote` присутствует и `tip_height > deadline_height` → reject с typed-ошибкой `QuoteExpired { deadline_height, tip_height }` + peer score (аналог `AcpRelayViolation`).
2. Тест: оферта с `deadline_height = tip - 1` → reject; `deadline_height = tip + 1` → accept; byte-identical детерминизм.
3. Зафиксировать семантику в `docs/spec/acp_messages.md` (сейчас этого раздела нет).

**Почему P0**: это единственное место Stage 5, где заявленная в ADR-0028 Am.H семантика («срок оферты height-based») не реализована вообще, при этом поле публично в wire и в UI-инспекторе консоли (`AcpInspector.tsx` показывает deadline) — UI обещает защиту, которой нет.

---

### BF-S5-007 (P1) — Multi-node тест синхронизируется `sleep(150ms)`

**Где**: `tests/agents_three_party_multinode.rs` (строки ~142, 147).

**Что не так**: после отправки relay/direct-кадра тест ждёт фиксированные 150 мс вместо poll-условия. Во-первых, это wall-clock-зависимость, которую проект запрещает в детерминизм-чеклисте для тестов; во-вторых — flaky на нагруженном CI (медленный loopback → флаки, быстрый → потеря времени).

**Фикс**: заменить на poll с дедлайном (`wait_until(|| handler.delivered(), timeout)` — в тесте уже есть `wait_for_tip_convergence` как прецедент), высотно-ограниченный.

---

### BF-S5-008 (P2) — grep-гейт «0 stubs» формально нарушен литералом в production-строках

**Где**: `crates/strangecoin-ui/locales/{en,ru,zh}/main.ftl:239-240` (`agent-activity-stub = stub - live source unavailable` / «заглушка - …») + `screens/agent_activity/feed.rs:69,102,143`.

**Что не так**: DoD S5-ui-P02 требует «0 stubs в production-строках (grep)». Литерал «stub» остался в production i18n-строках. Семантика честная (unavailable-маркировка, не фабрикация данных), но grep-гейт как сформулирован — red.

**Фикс** (один из двух):
1. Переименовать ключ в `agent-activity-unavailable` с текстом «live source unavailable (no fabricated data)» — grep «stub» в production-строках станет 0;
2. Либо зафиксировать в `docs/stage5/INVARIANTS_ENFORCED.md`, что гейт трактуется как «0 fabricated data», а не «0 вхождений слова stub» — тогда задокументировать allowlist.

Рекомендуется вариант 1 — дешевле и закрывает гейт буквально.

---

### BF-S5-009 (P2) — env-gated `mcp-cli` тест ассертит только 7 старых тулов

**Где**: `tests/mcp_server.rs` (`mcp_cli_reference_compat`, ~строки 801–814).

**Что не так**: реальный сторонний `uvx mcp-cli` прогоняется (env-gated), но в stdout проверяются только имена 7 до-Stage-5 тулов; 4 economy-тула (`estimate_fee`, `fee_history`, `get_userop_status`, `paymaster_quote`, `submit_userop`) не ассертятся. КГ S5-mcp-P01 «round-trip с in-process MCP-клиентом + env-gated mcp-cli» содержательно закрыт in-process-последовательностью (11/7), но reference-client-ветка слабее реестра.

**Фикс**: расширить список ожидаемых имён до 11 (они уже в `sdk/catalog/catalog.json` — читать из каталога, чтобы тест не расходился с single source).

---

### BF-S5-010 (P3, косметика) — неиспользуемый id пресета в wallet.rs

**Где**: `crates/strangecoin-ui/src/screens/wallet.rs:447`: `let _ = id;`. Пресет-кнопки не используют идентификатор; если planned-фича «запомнить выбранный пресет» не нужна — убрать параметр, если нужна — реализовать сохранение выбора в backend-состоянии.

---

### BF-S5-011 (P2) — `escrow_cost` = 2× dry-run пустого call (прокси, а не deposit+settle)

**Где**: `crates/strangecoin-api/src/methods.rs` (~855–863); задокументировано как FBP в ADR-0028 Am.H (`docs/ADR/0028-*.md:425-426`).

**Что не так**: для `acp_task` gas считается как «симуляция пустого call к vault × 2», а не dry-run реальных calldata `deposit`+`release`. Занижение/завышение зависит от фактической стоимости escrow-операций. Это честно помеченный FBP, но он попадает в `fee_quote`, который агент показывает контрагенту в NEGOTIATE.

**Фикс (Stage 6, не блокирует)**: dry-run с реальными селекторами `deposit(agent, amount)` / `release(task_id)` по шаблону calldata `escrow_submitter_v1`; до этого — в выводе `agent_estimateTaskCost` добавить поле `escrow_cost_mode: "2x_empty_call_proxy"` чтобы потребители не принимали прокси за точную оценку (одна строка, честность).

---

### BF-S5-012 (P2) — relay: получатель без `Capability::AcpRelay` не получает адресованные ему кадры

**Где**: `src/network/connection_loop.rs` (~строки 400, 476–484): форвард только к capability-пирам.

**Что не так**: дизайн-квирк задокументирован («unnegotiated peers simply never receive relay frames»), но с точки зрения получателя это сюрприз: узел, у которого relay выключен, не получает кадр, отправленный ЕМУ через relay-цепочку. Промпт S5-acp-P01 не запрещает такое, но семантика «доставка конечному получателю» нарушена в одном классе топологий (B без relay-флага за NAT C-релеем).

**Фикс**: разделить capability на «relay-forward» (участие в форвардинге) и «relay-recipient» (приём адресованных себе кадров — требует только верификации source-sig, уже реализованной в `validate_relay_frame`), либо явно задокументировать ограничение в `docs/spec/` + runbook `tools/devnet/agent/README.md` («получатель обязан включить `[acp] relay_enabled`»). Минимальный вариант — документация + warning-лог при отправке через relay адресату без известного capability.

---

### BF-S5-013 (P2) — пробел e2e: devnet-прогон UI на активном fee market

**Где**: покрытие тестов UI.

**Что не так**: КГ S5-ui-P01 «e2e smoke против devnet fee market» покрыт только mock-бэкендом (`tests/ui_fee_market.rs`) и неактивным рынком (`faucet_explorer_e2e.rs` — `available=false` до SCIP-3); активная ветка (SCIP-3 активирован, explorer `/fees` показывает burn>0, пресеты ≠ 0) покрыта лишь UI-бэкенд-сэмом (`tests/wallet_backend.rs:134-172`).

**Фикс**: расширить один из devnet-e2e тестов (`devnet_e2e.rs` или `cookbook_live_smoke.rs`) сценарием: активировать SCIP-3 devnet-override (`sc devnet scip activate 3 --at h`) → смайнить несколько блоков с transfer-нагрузкой → проверить через explorer REST `/api/v1/fees`: `active=true`, `burn_total>0`, `presets.standard>0`, parity c `eth_gasPrice`.

---

## 3. PARTIAL-отклонения от буквы промптов (не баги, но не покрыты гейтом «100%»)

| # | Промпт | Требование промпта | Фактическое состояние | Рекомендация |
|---|---|---|---|---|
| D-1 | S5-acp-P01.4 | «автоматическое обнаружение relay-пиров» в SDK | Discovery — injectable-only (`AcpPeerDiscovery`), RPC `agent_acpRelayPeers` не добавлен (FBP в runbook `tools/devnet/agent/README.md:64-67`) | Реализовать `agent_acpRelayPeers` в Stage 6 или перенести в RESIDUAL_RISKS (сейчас он только в runbook, не в stage-docs) |
| D-2 | S5-acp-P01.5 | «e2e 3-агентная сессия через relay» в `tests/acp_relay.rs` | В `acp_relay.rs` relay-хоп смоделирован (2-агентный parity); живой 3-агентный e2e — в `tests/agents_three_party_multinode.rs` | Содержательно закрыто; опционально добавить комментарий-кросссылку в `acp_relay.rs` |
| D-3 | S5-acp-P02.4 | «zero-balance агент завершает сделку» on-chain | Гибрид: sponsored UserOp пулится, но on-chain `release` исполняет node-relayer (`escrow_submitter_v1`); EntryPoint 0x08 не диспатчит `call_data` | Честный FBP в Am.H; полный UserOp-driven settlement — Stage 6 (зафиксировать в RESIDUAL_RISKS, сейчас только в Am.H) |
| D-4 | S5-ui-P02.1 | «settings — paymaster quota/депозит» | Paymaster quota/deposit в AA-экране (таб Paymaster), не в settings | Функционально эквивалентно; либо добавить ссылку/вкладку в settings, либо отметить в STAGE5_SUMMARY |
| D-5 | S5-mcp-P01.5 | parity «значения совпадают» | Parity подтверждён по unit-price; `fee_sc` transfer — не совпадает из-за BF-S5-001 | Закрывается BF-S5-001 |
| D-6 | S5-ui-P03.4 | Tauri skeleton «если решение включает wrapper» | Опущен — решение ADR-0033 PWA-first без wrapper | Корректно (опциональный пункт) |

---

## 4. Задокументированные FBP (проверены и подтверждены как честные — исправлять не требуется)

- **DKG → Stage 6+** (v1 trusted key holder, V-61) — ADR-0040, RESIDUAL_RISKS_STAGE6_PLUS.
- **Тег `0x1A`** вместо «первого свободного после 0x11» — промпт устарел (реестр занят snapshot/witness 0x12..0x18, sealed 0x19); коллизий нет, FBP в ADR-0034 и докстринге.
- **ADR-0028 Amendment H** вместо F — буквы F/G заняты BF-S4-P05/P07; содержательность design-коммита полная.
- **SCIP-0007** для staking (вместо «включить в SCIP-0006-пакет») — легитимный выбор нумерации, зафиксирован в ADR-0042.
- **FBP-1 (`a2cc628`)**: финальная редакция ADR-0040/SCIP-0005 в кодовом коммите — единственное нарушение amendment-first, задокументировано в VER-P01.
- **storage 0.2.0** — корректно: `SCHEMA_VERSION` остался 2, новые данные (`scip/registry`, paymaster quota) живут в `meta` CF монолита, schema крейта не менялась (условие «0.3.0 при schema-изменениях» не наступило).
- **`max_supply_pre_tail`/`tail_rate_num/den`/`tail_emission_activation_height`** — genesis-поля присутствуют (mainnet/testnet), activation height — `null` (TBD до mainnet freeze, честно).
- **Release-ассеты** — «не верифицировано локально» с причиной (нет `gh`/Docker/signing identity), а не «verified» — соответствует honesty-правилу.
- **withdrawal on-chain отложен в Stage 7** (pure-core функция есть) — FBP в STAGE5_SUMMARY, консервация балансов подтверждена тестом.

---

## 5. Порядок выполнения фиксов (предлагаемые коммиты, формат репозитория)

```
1. [BF-S5-001 | BF-S5-011] api: estimateTaskCost transfer gas + escrow_cost_mode flag
   — tests/mcp_server.rs: parity-кейс transfer (fee_sc == 21_000 × unit_price)
2. [BF-S5-002 | BF-S5-003] mcp: fee_history gasUsedRatio full-block + missing-height padding
   — золотой вектор полного блока; синхронно проверить eth.rs
3. [BF-S5-006] acp: enforce fee_quote deadline_height at admission (typed QuoteExpired)
   — spec-апдейт docs/spec/acp_messages.md + тест
4. [BF-S5-004 | BF-S5-005] ui: FeesPage oldest-block label + zh tip glossary
   — gen_i18n.py, ключ fee.oldestBlock en/ru/zh
5. [BF-S5-007] tests: replace sleep with height/poll conditions (multinode)
6. [BF-S5-008 | BF-S5-009 | BF-S5-010] ui/mcp: stub-rename, mcp-cli 11-tool assert, preset id
7. [BF-S5-012 | BF-S5-013] docs/tests: relay-recipient semantics + active-fee-market e2e
```

После фиксов: `cargo test --workspace` + `clippy -D warnings` + `gen_i18n.py --check` + `gen_tokens.py --check` + web vitest/axe; обновить `Changelog.md` (секция 5.0.x или Unreleased-фиксы) и пересчитать счётчики в `docs/stage5/STAGE5_SUMMARY.md`. Тег не пересоздавать — hotfix по прецеденту `v5.0.x`.

---

## 6. Что проверено и признано корректным (выборка evidence)

- **P01**: окно 2016, порог 3/4 по cumulative work без 256-битного умножения, реorg-безопасные freeze_window, монотонный registry, `sc_getScipStatus` (startHeight/endHeight/supportBps/totalWork), WS `ScipActivated`, CLI `sc scip list|status`, devnet-override только regtest, `tests/scip_signaling.rs` (7 тестов), registry в RocksDB `meta` с восстановлением.
- **P02**: `block_reward_at_height_with_gate` (u128, fixed-point), genesis-поля, `TailEmissionActivated` (EventBus/WS), `sc_getEmissionInfo` (BTreeMap, byte-identical), edge-тесты 0/u64::MAX/regtest-переход.
- **P03**: `next_base_fee` ±1/8 + floor (property 1000 блоков), `decompose_fee` точный, `validate_block_fees` fail-closed на tamper, header `base_fee_per_gas`, RBF по tip, `eth_gasPrice/feeHistory/maxPriorityFeePerGas` pure, `FEE_SC_PER_GAS` — 0 вхождений в crates/src/tests.
- **P04**: `txid = blake3(ciphertext || salt)`, `SEALED_REVEAL_DELAY=2`, honest `SealedInvalid`, admission до decrypt (caps/fee-floor/chain_id/nonce-commitment), fuzz `encrypted_envelope_decode`, V-61 в THREAT_MODEL.
- **P05**: UserOp codec v1 + golden, EntryPoint 0x08 precompile с bounded `VALIDATE_USER_OP_GAS_LIMIT`, изолированный UserOp-пул (`MempoolTrait` ×3), solvency pre-check (#33), opt-in `[aa] bundler_enabled`, шаблон `cargo strangecoin new --account` (session-key validator, social recovery).
- **P06**: `agent_sponsorTx` live (quota/rate-limit/deposit floor, `-32020/-32021/-32022`), `postOp` gas-actual, `faucet fund-paymaster`, `tests/{paymaster,paymaster_quota,faucet_paymaster}.rs`, stub-ветки удалены (grep `-32601` — только честные NotAvailable-маппинга SDK).
- **P07**: `ValidatorDeposit` tag 5, `stake/` ledger в SMT root (#19), min 1000 SC / max 5%, conservation-тест, `sc_getValidatorSet` (`pos_active: false`) + `sc_getDeposit`, гейт activation height.
- **MCP**: 11 tools / 7 resources подтверждены в коде и каталоге; `submit_userop` fail-closed `-32002` на stdio/HTTP/streamable; catalog codegen + CI-гейт; fuzz-arms 20; Am.16 (opt-in streamable 2025-03-26) реализован как в ADR.
- **ACP relay**: тег 0x1A без коллизий, source-sig до processing на каждом хопе, loop/hop/replay fail-closed + scoring, отдельный rate-limit bucket, V-65 в THREAT_MODEL v5.0.
- **VER**: инварианты 35/35 с evidence, amendment-first таблица с хэшами, determinism checklist без «не проверено», threat model v5.0, versions (root/core 5.0.0; net/mcp/ui/api/indexer 0.3.0; sdk/cli 0.2.0; vm-wasm 0.4.0), Changelog 5.0.0, annotated tag.

---

*Основание: аудит коммитов `f1a1625..befd9f9` (tag `v5.0.0-stage5`) на 2026-12-27. Все координаты строк — по состоянию на тег. Багфиксы BF-S5-001..006 обязательны к исправлению до старта Stage 6; остальное — по capacity.*
