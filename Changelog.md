# Changelog

## 5.0.12 — e2e активного fee market на devnet (BF-S5-013)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-31
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-013

- **Закрыт пробел e2e S5-ui-P01**: новый тест
  `tests/devnet_e2e.rs::devnet_active_fee_market_explorer_parity_with_eth_gas_price`
  (`#[cfg(feature = "explorer")]`) прогоняет буквальный CLI-оверрайд
  `sc devnet scip activate 3 --at 2`, активирует SCIP-3 на реальной regtest
  RocksDB-цепочке, крафтит 4 блока с подписанными transfer-нагрузками и
  проверяет через живой explorer REST `/api/v1/fees`: `active=true`,
  `burn_total>0`, `reward_split` сходится, `presets.standard>0` и точно совпадает
  с `eth_gasPrice`; добавлен CI-гейт `cargo test --features explorer --test devnet_e2e`.
- **Три попутных фикса, без которых сценарий BF-S5-013 не выполнялся**:
  1. `src/cli/devnet.rs` + `src/devnet_core.rs` — `sc devnet start` и
     `fork_from_snapshot` теперь пишут `META_CHAIN_ID = 3` в `Cf::Meta`;
     ранее `command_scip_activate` читал этот ключ, но никто его не записывал,
     поэтому CLI-оверрайд всегда отказывал (`refusing`) даже на regtest.
     Fail-closed проверка `chain_id == 3` сохранена.
  2. `src/lib.rs::craft_block_at_with_signals` — расчёт `parent_gas_used` для
     `base_fee_per_gas` приведён к валидируемому
     `parent_state.receipts` (`StateCache::to_state()`), а не `inner.receipts`:
     при последовательных fee-активных блоках с транзакциями заголовок
     расходился с `validate_and_apply` (`base fee mismatch: expected 392, got 400`).
- **Честные FBP**: `sc_devnetMine` (`mine_instant`) по-прежнему крафтит пустые
  блоки (drain только encrypted-mempool), а стандартный genesis на 10 000 SC не
  позволяет оплатить даже один 21 000-gas EIP-1559 transfer при base fee ≥ 1;
  поэтому тест использует devnet-only пополнение баланса в `Cf::State` и
  `test_support::craft_block_at`. Консенсус, genesis и режимы продакшн-майнинга
  не изменены.

---

## 5.0.11 — разделение relay-capability на forward и recipient (BF-S5-012)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-31
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-012

- **Получатель relay-кадров больше не обязан включать `[acp] relay_enabled`**:
  capability разделена на `Capability::AcpRelay = 0x100` (opt-in **форвардинг**)
  и `Capability::AcpRelayRecipient = 0x200` (по умолчанию **приём** финального
  хопа `hop_limit == 0`, адресованного локальным агентам). В
  `crates/strangecoin-net/src/peer/connection_loop.rs` локальный гейт и выбор
  пиров разделены: финальный хоп доставляется пирам с
  `AcpRelay | AcpRelayRecipient`, промежуточные хопы — только `AcpRelay`;
  узел без `AcpRelay` не форвардит кадры с `hop_limit > 0`. Проверка
  source-подписи (`validate_relay_frame`), dedup, path/hop-лимиты, бакет
  `acp_relay` и `AcpRelayViolation` scoring сохраняются. Пroduction-узел и
  multi-node devnet advertise `AcpRelayRecipient` по умолчанию (forwarder
  advertise оба бита из-за AND-переговоров HELLO). Wire-формат кадра `0x1A`,
  20-байтовый HELLO, `MIN_PROTO_VERSION = 2` и консенсус не меняются.
  Зафиксирован честный FBP: со старым релеем `v5.0.0` (не знающим `0x200`)
  получателю всё ещё нужен `[acp] relay_enabled`. Обновлены
  `docs/ADR/0034-relayed-acp.md` (Amendment A, до кода),
  `docs/spec/acp_messages.md` §12.1, `tools/devnet/agent/README.md`,
  `docs/spec/devnet.md` и V-65 в threat model; добавлены интеграционные тесты
  `crates/strangecoin-net/tests/acp_relay_capabilities.rs` на реальных Noise-сессиях.

---

## 5.0.10 — честная маркировка `escrow_cost` в `agent_estimateTaskCost` (BF-S5-011)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-31
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-011

- **Явный FBP-режим оценки escrow**: в ответ `agent_estimateTaskCost` добавлено
  аддитивное поле `"escrow_cost_mode": "2x_empty_call_proxy"` — `escrow_cost`
  получается как 2 × dry-run пустого call к `EscrowVault`, а не как dry-run
  реальных `deposit`+`release`. Агент, показывающий `fee_quote` контрагенту в
  `ACP_NEGOTIATE`, теперь видит, что это прокси, а не точная стоимость
  escrow-операций. Wire-формат `AcpFeeQuote` и консенсус не меняются; точный
  расчёт по селекторам `strangecoin_core::escrow` остаётся работой Stage 6.
  Обновлены `docs/spec/agent_integration.md` §5.4 и
  `docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md` (Amendment H);
  ассерты добавлены в `tests/mcp_server.rs` и `tests/agent_rpc.rs`.

---

## 5.0.9 — стабильные widget-id у пресетов комиссии (BF-S5-010)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-30
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-010

- **Устранён неиспользуемый `id` пресета**: в
  `crates/strangecoin-ui/src/screens/wallet.rs` удалён `let _ = id;` —
  кнопки `low`/`standard`/`high` теперь рисуются через общий
  `screens::settings::action_button`, который привязывает рендер к стабильному
  `focus::widget_id(&WidgetMeta::new(id, "button", label))`, минимальному
  touch-target и focus-ring. Идентификаторы
  `wallet-fee-preset-{low,standard,high}` вынесены в общую константу
  `FEE_PRESET_IDS`, используемую и в `WalletScreen::a11y_probes`, и в рендере,
  поэтому a11y-probes и реальные виджеты больше не расходятся. Состояние
  «запомнить выбранный пресет» в бэкенде не вводилось (пресет — чистая функция
  рыночных перцентилей); поведение по клику не изменилось.

---

## 5.0.8 — env-gated `mcp-cli` тест сверяется с каталогом (BF-S5-009)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-30
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-009

- **Полный набор тулов в reference-клиенте**: `tests/mcp_server.rs`
  (`mcp_cli_reference_compat`) теперь берёт ожидаемые имена инструментов из
  `sdk/catalog/catalog.json` (single source, 11 тулов на текущий момент)
  вместо хардкода 7 до-Stage-5 имён — economy-тулы `fee_history`,
  `get_userop_status`, `paymaster_quote`, `submit_userop` тоже ассертятся.
  Хардкод spec-порядка в всегда-активном `mcp_lifecycle_mcp_cli_sequence`
  сохранён как отдельный gate. Описание прогона обновлено в
  `docs/spec/mcp_server.md` §9.1.

---

## 5.0.7 — grep-гейт «0 stubs» в production-строках (BF-S5-008)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-29
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-008

- **Честная unavailable-маркировка без литерала «stub»**: ключ
  `agent-activity-stub` → `agent-activity-unavailable` в
  `assets/design/i18n/{en,ru,zh}/ui.ftl` и регенерированных
  `crates/strangecoin-ui/locales/{en,ru,zh}/main.ftl`
  (`en`: «live source unavailable (no fabricated data)»,
  `ru`: «живой источник недоступен (данные не фабрикуются)»,
  `zh`: «无实时数据源（不伪造数据）»). Обновлены аксессор
  `Localization::agent_activity_unavailable`, рендер и a11y-probe
  `agent-activity-status-unavailable` в
  `crates/strangecoin-ui/src/screens/agent_activity/feed.rs`, комментарии в
  `crates/strangecoin-ui/src/backend.rs`, а также внутренний id
  `activity-unavailable-XX` / хелпер `unavailable_row` в `src/api/mod.rs`.
  Семантика `available: false` (без фабрикации данных) не изменилась.
- **Гейт против регресса**: `tools/web-kit/gen_i18n.py --check` теперь
  отклоняет `stub`/`заглушка`/`占位` во всех production-строках en/ru/zh
  (`verify_no_stub_literals`); ожидаемый текст зафиксирован в
  `docs/spec/ui_professional.md` §7.4.1.

---

## 5.0.6 — Multi-node ACP тест без фиксированных sleep (BF-S5-007)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-29
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-007

- **Детерминизм multi-node теста**: в `tests/agents_three_party_multinode.rs`
  удалены фиксированные `sleep(150ms)` после relay/direct ACP-кадров и
  `sleep(300ms)` после `devnet.shutdown()`. Доставка кадра подтверждается
  state-based poll'ом write-ahead replay-nonce в `meta` CF (`MetaNonceStore`,
  `AcpHandler::admit_nonce`) на всех конечных узлах relay-веера / целевом узле
  direct-отправки; остановка P2P mesh — poll'ом до пустого
  `peer_manager.connected_peers()` на всех узлах. Оба ожидания ограничены
  числом попыток (`MAX_DELIVERY_POLLS = 160`, wake-up 50 мс только как триггер),
  по прецеденту `MultiNodeDevnet::wait_for_tip_convergence`; wall-clock
  задержек в derivable-состоянии теста больше нет. `MetaNonceStore::key`
  открыт как единственный источник формата ключа, в `MultiNodeDevnet` добавлены
  `acp_last_nonce`, `wait_for_acp_nonce`, `wait_for_mesh_shutdown`.

---

## 5.0.5 — ACP `fee_quote.deadline_height` enforcement (BF-S5-006)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-29
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-006

- **Срок оферты стал обязательным**: `AcpHandler` на admission `ACP_NEGOTIATE`
  (quote response) и `ACP_TASK` (по записанному quote пары) сверяет
  `fee_quote.deadline_height` с `tip_height = chain_len() - 1`. При
  `tip_height > deadline_height` возвращается типизированная ошибка
  `AcpReject::QuoteExpired { deadline_height, tip_height }` с peer-скорингом
  `AcpViolation::QuoteExpired` (−0.1 / 2 units); истекшая оферта не попадает в
  карту quote и не проходит lifecycle/settlement. Граница `==` валидна,
  legacy `fee_quote: None` остаётся совместимым; релей-хоп проверяет только
  подпись источника. Семантика зафиксирована в `docs/spec/acp_messages.md` §5.1
  и §9, `docs/spec/agent_integration.md` §5.4, `docs/ADR/0028-…` (Am.H) и
  `docs/stage5/INVARIANTS_ENFORCED.md` (п. 3 determinism checklist).
  Evidence: `tests/acp_messages.rs::{acp_fee_quote_deadline_enforced,
  acp_task_rejects_expired_recorded_quote}` (истечение, граница, legacy,
  TASK с истёкшим quote, byte-identical детерминизм).

---

## 5.0.4 — zh-перевод fee-tip: «顶» → «小费» (BF-S5-005)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-29
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-005

- **zh i18n**: `tx-detail-fee-unavailable` переведён как
  «费用拆分不可用（无小费收据）» вместо «…（无区块顶收据）» — «顶» означает
  вершину цепи, а не майнерский tip (`no tip receipt`). Исправлен источник
  `assets/design/i18n/zh/ui.ftl`, перегенерирован каталог
  `crates/strangecoin-ui/locales/zh/main.ftl`; терминологическая норма
  «tip (fee)» → «小费» зафиксирована в `docs/spec/ui_professional.md` §4.2 и
  проверяется гейтом `tools/web-kit/gen_i18n.py --check`.

---

## 5.0.3 — Explorer FeesPage oldest-block label (BF-S5-004)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-29
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-004

- **Explorer FeesPage**: `oldest_block` отображается под новым ключом
  `fee.oldestBlock` («Oldest block» / «Старейший блок» / «最旧区块») вместо
  `overview.tip` («Tip») — высота окна fee history больше не читается как размер
  чаевых майнеру. Ключ добавлен в `assets/design/i18n/{en,ru,zh}/explorer.ftl`
  и `key_map.toml`, каталоги перегенерированы через `gen_i18n.py`, обновлены
  golden-снапшот и smoke-ассерт (100% en/ru/zh паритет).

---

## 5.0.2 — `fee_history` full-block ratio + missing-height padding (BF-S5-002 / BF-S5-003)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-28
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-002, BF-S5-003

- **`gasUsedRatio` полного блока**: общий pure-хелпер `gas_used_ratio_str`
  выдаёт `"1.0000"` вместо `"0.10000"` (= 0.1) при
  `gas_used == BLOCK_GAS_LIMIT` в MCP `fee_history` и `eth_feeHistory`
  (BF-S5-002; золотые векторы в `crates/strangecoin-mcp/tests/determinism.rs`
  и `crates/strangecoin-api/src/eth.rs`).
- **Пропуски высот**: оба зеркала теперь держат ровно одну строку на каждую
  высоту `[oldestBlock..=newest]`; отсутствующий блок заполняется нулевой
  строкой (`0` / `"0.0000"` / нулевые rewards, в RPC — `"0x0"`) вместо
  `continue`, что убирает смещение позиционных индексов у клиентов
  (BF-S5-003). Контракт зафиксирован в `docs/spec/{mcp_server,rpc_api,explorer_api}.md`;
  детерминизм подтверждён N=3 подписанными ответами MCP.

---

## 5.0.1 — `agent_estimateTaskCost` transfer gas fix (BF-S5-001)

**Status**: Unreleased / post-`v5.0.0-stage5` bugfix, stage tag stays immutable
**Date**: 2026-12-27
**Prompt**: `analytics/BUGFIXES-stage5.md` BF-S5-001

- **`agent_estimateTaskCost`**: `type: "transfer"` теперь оценивается в
  консенсусные `TRANSFER_GAS_COST = 21_000` газа (ADR-0039) вместо `0`, поэтому
  `gas_units`, `fee_sc`, `total_sc`, `fee_quote.gas_units` и `declared_gas`
  для `sponsor_quote` соответствуют реальной стоимости перевода и MCP
  `estimate_fee`. Parity-тест проверяет `fee_sc == 21_000 × unit_price` на
  активном fee market; честные пометки обновлены в `docs/ADR/0029-mcp-server.md`
  (Amendment 15 FBP (a)) и `docs/spec/agent_integration.md` §5.4.

---

## 4.0.1 — agent devnet scope honesty + batched cookbook example (BF-S4-P05)

**Status**: Unreleased / post-`v4.0.0-stage4` bugfix, stage tag stays immutable
**Date**: 2026-12-11
**Prompt**: `analytics/BUGFIXES-prompt4.md` BF-S4-P05

### Что сделано

- **Agent devnet**: КГ AI-P05 «одна команда → N нод» закрыта честной
  реклассификацией — одна in-process regtest-цепь + N агент-идентичностей;
  multi-node P2P перенесён в `analytics/BACKLOG.md` §5 и ADR-0028 Amendment F.
  Никаких новых нод/портов/keystore в CLI не добавлено.
- **Batched-tx cookbook (b′)**: исполняемый сценарий из трёх записей через
  общий `BatchExecutor` WAT и `core::batch::encode_execute` на in-process
  devnet'е; пир-зависимость WAT-источника — `crates/strangecoin-vm-wasm/examples/
  batch_executor.rs` (один источник на example и RPC-путь). Sponsored tx
  остаётся типизированным stub'ом Stage 5.
- **SDK**: типизированные хелперы `signAndSubmitBatch` (TypeScript) и
  `sign_and_submit_batch` (Python) поверх `agent_signAndSubmitBatch`; примеры
  env-gated (нужны живой узел и токен сессии), детерминированные mock-тесты
  хелперов гоняются в CI.
- **Доки**: `docs/spec/{devnet,sdk}.md`, `docs/agents/cookbook.md`,
  `tools/devnet/agent/README.md`, `analytics/prompt-stage4.md` КГ.

**FBP**: live RPC-путь batch'а требует `[rpc] agent_signer = "node_seed"` и
задеплоенного `BatchExecutor`; Rust-пример проверяет codec+WAT in-process, не
сетевой метод. TypeScript/npm-тесты — CI-only (нет Node.js на хосте).

---

## 5.0.0 — Economy (tail emission activation, EIP-1559, threshold mempool, AA + paymaster) + agent-economy (MCP tools, ACP relay, fee/AA UI)

**Status**: Released — closed by `S5-VER-P02` (DoD 11/11, annotated tag
`v5.0.0-stage5`, evidence in `docs/stage5/STAGE5_SUMMARY.md`).
**Date**: 2026-12-24
All entries below are pre-mainnet breaking changes; mainnet is not launched
(SCIP-0001 + BUG-S1-013/015 ops-gates remain).

### Breaking summary (pre-mainnet)

- **Header / wire**: `base_fee_per_gas` + `scip_signals`; `FORMAT_VERSION` 8 → 9
  (fee market) → 10 (sealed/reveal) → 11 (`ValidatorDeposit`); mainnet/testnet
  genesis hashes and golden vectors regenerated; new tx tags `3` (sealed), `4`
  (reveal), `5` (validator deposit); new network tags `0x19` (`SEALED_TX`) and
  `0x1A` (`ACP_RELAY`), capabilities `EncryptedMempool = 0x80` and
  `AcpRelay = 0x100`.
- **Fees / transactions**: flat `fee` replaced with `max_fee_per_gas` +
  `max_priority_fee_per_gas` (SCIP-0003); `FEE_SC_PER_GAS` removed; fee split
  into burn + miner tip (invariant #20/#31 live); `UserOperation` codec v1 with
  EntryPoint precompile `0x08` (SCIP-0006); threshold-encrypted sealed carriers
  with `txid = blake3(ciphertext || salt)` (SCIP-0005); `ValidatorDeposit` tag 5
  (SCIP-0007).
- **SCIP activations** (`STAGE5_SCIP_VERSIONS = [(3,2),(4,3),(5,4),(6,5),(7,6)]`):
  on-chain `scip_signals` in headers, ≥75% cumulative work over 2016-block
  windows, monotone/final `ActivationRegistry` (#35); tail emission (SCIP-0004),
  sealed/reveal (SCIP-0005), AA/EntryPoint (SCIP-0006) and validator deposits
  (SCIP-0007) are gated by their registry heights; `pos_active: false`.
- **Config / RPC / UI**: `[mempool] encrypted_mode`, `[aa] bundler_enabled`,
  `[acp] relay_enabled` (all opt-in, config.toml + restart); new `eth_*`,
  `sc_*`, `agent_*` and MCP fee/UserOp/paymaster surfaces; fee-market and AA UX
  in egui + all three SPAs.

### Breaking (fees, S5-core-P03 / ADR-0039 / SCIP-0003)

- **Header**: `base_fee_per_gas` added after `scip_signals`; `FORMAT_VERSION`
  8 → 9, `HEADER_WIRE_LEN` 229 → 237; mainnet/testnet genesis hashes
  regenerated. Old wire peers are rejected.
- **Transactions**: the flat `fee` field of Transfer/Create/Call is replaced
  by `max_fee_per_gas` + `max_priority_fee_per_gas` (EIP-1559). Fee fields are
  part of the signed preimage and txid; all fixtures/constructors change.
- **Consensus**: the fee market activates at the SCIP-3 height
  (`consensus_version >= 2`). Before activation fees remain zero; after it the
  base fee adjusts ±1/8 per block around a 50% gas target and the paid fee
  splits into burn (supply reduction) + miner tip. Invariant #20 becomes
  structurally enforced.
- **Gas**: transfers consume the fixed `TRANSFER_GAS_COST = 21_000` while the
  fee market is active (previously zero in the block gas guard/receipts).
- **RPC/fee UX**: `eth_gasPrice`, `eth_feeHistory`, `eth_maxPriorityFeePerGas`
  are live pure functions of chain state; `agent_estimateTaskCost` and MCP
  `estimate_fee` now quote real base + tip. The hardcoded `FEE_SC_PER_GAS`
  constant and the `fees_fixed_until_stage5` marker are removed.
- **Wire/genesis**: `genesis.json` / `genesis-testnet.json` gain
  `base_fee_per_gas_initial` and `base_fee_floor` (integer atomic units).

### Breaking (threshold-encryption mempool, S5-core-P04 / ADR-0040 / SCIP-0005)

- **Wire**: `FORMAT_VERSION` 9 → 10; new transaction tags `TX_TAG_SEALED = 3`
  (`Sealed` carrier: open fee bid/gas/size/chain-id/nonce-commitment/salt/nonce
  + ChaCha20-Poly1305 ciphertext) and `TX_TAG_REVEAL = 4` (deferred opening
  with duplicated ciphertext; `txid(sealed) = blake3(ciphertext || salt)`,
  invariant #12 extension). Header layout unchanged; genesis hashes and golden
  vectors regenerated.
- **Receipts**: `TxStatus` adds `SealedPending` (canonical byte 4) and
  `SealedInvalid` (byte 5) — honest non-success statuses for the deferred
  execution path (carrier at `H`, reveal at `H + SEALED_REVEAL_DELAY = 2`).
- **Network**: new `SEALED_TX` tag `0x19` (feature `strangecoin-net/encrypted`,
  enabled by root `net`), HELLO capability `EncryptedMempool = 0x80`, separate
  rate-limit bucket `encrypted_tx` (default `"1000/10s"`); malformed/oversize
  envelopes are protocol violations scored by the peer manager.
- **Config/RPC**: `[mempool] encrypted_mode` (default `false`; mainnet
  fail-closed), `sc_sendSealedTransaction` / `sc_getSealedTransaction`,
  `sc_getMempool` unchanged (plain pool only). `sc_devnetMine` includes
  encrypted-pool carriers/reveals; `sc devnet start --encrypted` is a
  DEVNET-only opt-in with a deterministic devnet key holder + forced SCIP-5.
- **Consensus**: sealed/reveal types require `consensus_version >= 4`
  (SCIP-5); a reveal must reference a committed carrier at `sealed_height`,
  cannot repeat, and an invalid decrypt yields `SealedInvalid` with no state
  change and no miner fee.

### Breaking (account abstraction, S5-core-P05 / ADR-0041 / SCIP-0006)

- **Wire/format**: the canonical `UserOperation` codec has its own
  `USER_OP_FORMAT_VERSION = 1` (separate namespace from `txid`); the shared
  `FORMAT_VERSION`/header/genesis hashes do **not** change. A bundled UserOp
  is carried by an ordinary `Transaction::Call` to precompile `0x08`
  (ADR-0015 reserved range extended from `0x01..=0x07`).
- **Consensus**: EntryPoint dispatch and UserOp admission activate only at
  SCIP-6 (`consensus_version >= 5`, registry-derived height); before that,
  `0x08` calls and UserOps are unknown/rejected. Delegated `validateUserOp`
  is a read-only staticcall with a hard `VALIDATE_USER_OP_GAS_LIMIT`.
- **Mempool**: new isolated `UserOperationMempool` implementing the new core
  `MempoolTrait`; fee floor from EIP-1559, paymaster solvency before inclusion
  (#33), `MAX_PENDING_USEROPS`, RBF by tip, strict isolation from the tx pool
  (#32).
- **RPC/config**: `eth_sendUserOperation`, `eth_getUserOperationByHash`,
  `eth_getUserOperationReceipt` (tip-only), `sc_getUserOpPool`; opt-in
  `[aa] bundler_enabled = false` (config.toml + restart, never a live toggle),
  `cargo strangecoin new <name> --account` template. `agent_signAndSubmitBatch`
  and `core::batch` semantics are unchanged.
- **Honesty**: `agent_sponsorTx` is **live** since S5-core-P06 / ADR-0032
  (on-chain paymaster contract deposits, same-block `postOp` gas-actual
  settlement, quota/rate/solvency floor, typed `-32020/-32021/-32022`, live
  `sponsor_tx` activity rows); the sponsor signature is produced by a
  deterministic node paymaster subkey. Full AA/fee UX remains S5-ui-P02.
  Bundler censorship (V-62) is documented with local mitigations only.

### Breaking (staking skeleton, S5-core-P07 / ADR-0042 / SCIP-0007)

- **Wire**: `FORMAT_VERSION` 10 → 11; new transaction tag
  `TX_TAG_VALIDATOR_DEPOSIT = 5` (`ValidatorDepositTx {validator, amount}`
  moves atomic SC units from the sender into the domain-separated synthetic
  account `stake/<validator>`). Header layout unchanged; mainnet/testnet
  genesis hashes and all golden vectors regenerated in the same commit.
- **Consensus**: a new `ValidatorDeposit` transaction type activates only at
  SCIP-7 (`consensus_version >= 6`, registry entry `(7, 6)`); before that it is
  rejected as unknown at admission and block validation. Deposits are gas-free
  bookkeeping: min stake 1000 SC and max 5% of supply; the ledger is committed
  by the existing SMT state root (invariant #19), with exact conservation.
- **State/RPC**: `sc_getValidatorSet` replaced the PoW-only stub with the real
  deposit list and `pos_active: false`; new `sc_getDeposit {validator}`. PoS
  phase, rewards, slashing, lock-up and validator rotation remain Stage 7.
  On-chain withdrawal is deferred to Stage 7 (v1 exposes a pure-core function);
  `genesis.json` / `genesis-testnet.json` accept pinned min/max stake fields.

### Already landed in this cycle

- `S5-core-P01`: SCIP on-chain signaling + activation registry (ADR-0037).
- `S5-core-P02`: tail emission activation (ADR-0038, SCIP-0004), integer
  genesis tail-rate fields, `sc_getEmissionInfo`, WS activation events.
- `S5-core-P05`: protocol-level account abstraction (ADR-0041, SCIP-0006;
  UserOperation codec v1, EntryPoint precompile `0x08`, isolated pool +
  `MempoolTrait`, opt-in bundler, session-key/social-recovery examples,
  `--account` template, 4 RPC methods; candidate invariants #32/#33 and
  V-62 delta docs).
- `S5-core-P04`: threshold encryption mempool (ADR-0040, SCIP-0005; v1 trusted
  key holder, deferred execution at `H + N`, `SealedInvalid` receipts,
   encrypted-mode RPC/config/wire, fuzz `encrypted_envelope_decode` — CI-only).
- `S5-core-P06`: real paymaster + live `agent_sponsorTx` (ADR-0032, quota/rate/
  deposit-floor V-48 mitigation, `postOp` gas-actual, typed sponsor errors).
- `S5-core-P07`: staking infrastructure placeholder (ADR-0042, SCIP-0007;
  `ValidatorDeposit` tag 5, `FORMAT_VERSION` 11, regen genesis hashes, SCIP-7
  gate, state-root-committed `stake/` ledger, honest `pos_active:false` RPC,
  `tests/staking.rs` core + e2e; Stage 7 PoS/rewards/slashing remain deferred).
- `S5-mcp-P01`: economy toolset (ADR-0029 amendment 15; `estimate_fee` flat
  form, paginated `fee_history`, `get_userop_status`, read-only
  `paymaster_quote`, session-gated `submit_userop`, `chain://fees|userop|
  paymaster`; spec v1.3).
- `S5-mcp-P02`: MCP spec-upgrade decision + fee/UserOp subscriptions (ADR-0029
  amendment 16, spec v1.4). Opt-in 2025-03-26 streamable HTTP at
  `/mcp/stream` (`[mcp] streamable_http`, default off) alongside unchanged
  stdio/legacy HTTP+SSE; `initialize` version negotiation, resumable SSE
  (`id:`/`Last-Event-ID`), same Noise-XX sessions, signed envelopes and
  fail-closed write auth. `subscribe_events` gains `FeeDelta`,
  `UserOpLifecycle` (submitted→pooled→bundled→included/rejected) and
  `EscrowFeeContext`; bounded ≤64-event frames, height-ordered, indexer schema
   unchanged. FBP: opt-in separate endpoint, no OAuth 2.1, spec text not
   fetched locally; fuzz 17→20 arms, CI-only coverage run.
- `S5-acp-P01`: third-peer ACP gossip relay (ADR-0034, V-65). Additive wire
   tag `0x1A` (`ACP_RELAY`) carrying the source-signed envelope byte-identically
   plus a bounded `relay_path`/`hop_limit`; opt-in `Capability::AcpRelay = 0x100`
   (`[acp] relay_enabled`, default off) and a dedicated
   `rate_limit_per_type.acp_relay` bucket. Relay nodes verify the source
   signature only (`validate_relay_frame`); the final hop alone charges the
   path-independent nonce and performs the on-chain escrow settlement. Loop /
   hop / forged-source violations feed the ADR-0022 ladder via
   `AcpRelayViolation`; best-effort delivery, no ack. SDK gains an injected
   relay discovery/sink seam with honest own-node `agent_acpSend` fallback and
   typed `AcpRelayUnavailable`. FBP: tag `0x1A` (prompt's "next after `0x11`"
   stale — snapshot/witness/sealed ranges occupy `0x12..=0x19`), `Capability`
    repr `u8`→`u32` (HELLO wire unchanged), no explicit target field (broadcast
    + bounded hops), SDK discovery injected in v1.
- `S5-acp-P02`: fee-aware ACP + multi-node agent devnet (ADR-0028 Amendment H).
    N real Noise P2P nodes in one process with commitment-verified snapshot
    bootstrap; `--nodes N` / `--single` in `cargo strangecoin agent devnet`;
    fee-aware `agent_estimateTaskCost` (read-only `sponsor_quote` +
    `fee_quote.deadline_height`, parity with MCP `estimate_fee`) and
    `ACP_NEGOTIATE.fee_quote`; `tests/agents_three_party_multinode.rs`. FBP:
    letter H (F/G occupied), sponsored settle v1.
- `S5-ui-P01`: fee-market UX (ADR-0036 Am.F + ADR-0024 Am.F): send presets,
    `fee_history` view, burn/tip decomposition matching invariant #20/#31 in
    both egui and web explorer, parity with `eth_feeHistory`, i18n + AA gate.
- `S5-ui-P02`: AA UX (ADR-0036 Am.G + ADR-0024 Am.G): session-key lifecycle,
    social recovery, sponsored-tx badge and UserOp lifecycle on live backends,
    0 stubs; unified AA + axe 0 critical + i18n 100%.
- `S5-ui-P03`: mobile strategy PWA-first (ADR-0033) + egui a11y maturity
    (ADR-0031 Am.H): responsive pass (720px/480px breakpoints, safe-area,
    44px targets) and token-derived Web App Manifests on all three SPAs,
    `gen_pwa.py --check` + `tests/responsive.test.ts`; no "mobile app soon"
    promise; native wrapper, offline keystore and push deferred to Stage 6+.
- `S5-VER-P01`: 35/35 invariants (30 baseline + #31..#35), threat model v5.0
    (`docs/security/THREAT_MODEL.md` V-61..V-66), amendment-first 14/14 doc→code
    audit with FBP `a2cc628`, Stage 6+ residuals, determinism checklist.
- `S5-VER-P02`: DoD 11/11 (`docs/stage5/STAGE5_SUMMARY.md`), honesty audit,
    version sync root/core `5.0.0`, annotated tag `v5.0.0-stage5`.

---

## 4.0.0 — Dev-experience + AI agents (JSON-RPC, SDK, devnet, indexer, explorer, faucet, MCP hardening, ACP settlement, web UI)

**Status**: Released — annotated tag `v4.0.0-stage4` (S4-VER-P02). Release asset
verification remains an explicit FBP (CI-only, no `gh`/signing identity on the
development host; see `docs/stage4/STAGE4_SUMMARY.md` §6).
**Date**: 2026-12-09
**Prompts**: `AI-P01`..`AI-P09`, `UI-P01`..`UI-P05`, `S4-core-P01`..`S4-core-P08`, `S4-ui-P01`..`S4-ui-P04`, `S4-res-P01`..`S4-res-P04`, `S4-VER-P01`..`S4-VER-P02`
(`analytics/prompt-stage3.md` §8..§10, `analytics/prompt-stage4.md`, `analytics/BACKLOG.md`).

### Что сделано

- **ADRs**: ADR-0028 (agent vision + account model, Amendments A–C), ADR-0029
  (MCP server), ADR-0030 (ACP transport + Amendment A: real settlement),
  ADR-0031 (professional UI, Amendments A–G), ADR-0036 (web UI stack:
  SolidJS + Vite + TS, npm pin policy — Amendments for S4-ui-P01/P02/B),
  ADR-0024 Amendment C (indexer ACP payload + escrow lifecycle projections),
  ADR-0026 Amendment B (P2P snapshot wire transport: commitment-first,
  capability gating, freshness by height, dedicated rate-limit buckets),
  ADR-0024 Amendment D (P2P witness wire semantics, canonical v1 codec reused
  without a version bump), ADR-0024 Amendment E (witness v2: storage-sibling
  proofs, code preimages, gas-bounded stateless VM verification,
   `WitnessV2=0x40` capability negotiation), ADR-0028 Amendment E (full wallet
   extraction: shim-free monolith, feature-gated node identity, closed LevelDB
   window) + ADR-0008 migration-window closure note.
- **MCP** (AI-P02): `crates/strangecoin-mcp/` — 7 tools, 4 resources, JSON-RPC
  2.0 with Ed25519-signed responses, stdio + Noise-XX-over-HTTP/SSE; in-process
  `[mcp]` surface and `--mcp-stdio` mode.
- **ACP** (AI-P03 + AI-P08): 4 signed wire messages (`0x0E..=0x11`), escrow
  calldata codec + `EscrowVault` WAT example, replay protection. AI-P08
  replaces the production stub with `RealEscrowVault` (receipt-checked
  on-chain release/refund), adds a persistent ACP lifecycle state machine
  (`NEGOTIATED → TASKED → SETTLED | REVOKED | TIMEOUT`) in the `meta` CF, a
  height-driven automatic timeout refund (`refund_timeout` selector), a
   deterministic relayer subkey derived from the node seed, and the
   `--deploy-escrow` devnet flag. `NoopEscrowVault` remains test/fuzz-only.
   **AI-P09**: typed ACP/MCP bindings in Rust/TS/Python — `agent_acpSend`
   relay on both `:9002` and `:8545` (same `AcpHandler`, session token + typed
   `-32048..-32051` errors), client-side ACP lifecycle mirror, MCP tool/resource
   catalog codegen from the crate registry, and `docs/agents/cookbook.md`
   (Claude/GPT, LangChain, AutoGen, CrewAI, security notes). Parity test
   `tests/agent_acp_relay.rs` proves identical on-chain settlement. Breaking:
   `ApiContext::new_live` gained a relay argument; `AcpClient::relay_send`
   now takes `(RpcClient, token, envelope)` instead of returning a stub.
- **Wire snapshot sync** (S4-res-P01): new P2P `GET_SNAPSHOT` /
  `SNAPSHOT_HEADER` / `SNAPSHOT_CHUNK` messages (`0x12..=0x14`, feature
  `strangecoin-net/snapshot`) carry the unchanged `.scsnap` v2 bytes over the
  existing Noise-XX transport. Commitment-first header check, 32 KiB chunks,
  256 MiB cap, HELLO capability `Snapshot=0x10`, freshness by peer-advertised
  height (`[sync]`), dedicated `get_snapshot`/`snapshot_chunk` buckets and
  `SnapshotViolation` scoring. A fresh node imports before `Node::new` and
  falls back honestly to full replay if no snapshot peer is usable;
  `tests/snapshot_wire.rs` (7 tests). THREAT_MODEL v3.5 adds V-48..V-50.
- **Wire witness relay** (S4-res-P02): `GET_WITNESS`/`WITNESS` (`0x15/0x16`,
  feature `strangecoin-net/witness`) carry the canonical v1 `StateWitness`
  bytes over Noise-XX; HELLO capability `Witness=0x20` is advertised only with
  `[sync] enabled`. A light peer verifies the body statelessly against an
  already-verified parent root; malformed/forged/missing witnesses are
  rejected and feed `WitnessViolation` into peer scoring, with dedicated
  `get_witness`/`witness` rate buckets. Full nodes serve from an optional
  content-addressed LRU (`[sync] witness_cache_capacity`, `0` = off). The
  format version stays `1` — v2/Create-Call remain a separate track.
   `tests/stateless_light_client.rs` gains 4 network-path tests; the
   `state_witness_decode` fuzz target is the 15th `nightly.yml` matrix job
   (coverage run CI-only; local stub harness: 8 inputs, 0 panics).
- **Stateless VM verification v2** (S4-res-P03): `WITNESS_FORMAT_VERSION=2`
   adds full storage-sibling proofs for touched contracts and code preimages
   checked against `code_hash`; `verify_block_stateless_with_vm` rebuilds a
   partial state, executes Create/Call blocks with an injected `VmExecutor`
   (core stays 0 I/O) and re-commits the post `storage_root` through the SMT.
   v1 bodies stay decodable read-only, `GET_WITNESS_V2`/`WITNESS_V2`
   (`0x17/0x18`) are negotiated via `Capability::WitnessV2=0x40`, and a
   version mismatch is a typed error without peer penalty. Differential tests
   compare full and stateless verdicts/roots on a deterministic contract
   corpus; the verify path is gas-bounded by `BLOCK_GAS_LIMIT`.
- **JSON-RPC server** (S4-core-P01): production `eth_*`/`sc_*` surface wired
  into the node — HTTP `/rpc` + WS `/ws` on axum, `ChainBackend` over
  `BlockchainFacade`, EventBus-driven subscriptions, opt-in `[rpc]` config and
  a literal `--headless` flag; `docs/spec/rpc_api.md`. Honest stubs: tip-only
  receipts/logs, historical calls typed as unsupported, no node-side signing.
- **Web explorer SPA** (S4-ui-P01): `tools/explorer/web/` — SolidJS + Vite +
  TypeScript hash-routed 6 pages (overview, block, transaction, address,
  contract, search) over the S4-core-P05 REST backend, with configurable
  `apiBaseUrl`/`rpcUrl` (no hardcoded origin), 139-key en/ru/zh i18n,
  ADR-0031 tokens ported via `assets/design/tokens.toml` → generated CSS,
  axe-core 4.9.1 a11y gate (0 critical), 21 vitest tests incl. a six-page HTTP
  smoke and snapshots, and a new `ci.yml` `web-ui` job publishing a static
  artifact. Honest `unavailable` markers for difficulty/emission/peers,
  tip-only receipts/events, ABI/verification and witness data. FBPs in
  `docs/spec/ui_web.md` §9 (no live devnet+explorer, `0x`-hash workaround,
     hash routing, artifact-only Pages publication until S4-ui-P03).
- **Agent console web SPA** (S4-ui-P02): `tools/agent-console/` — five hash-routed
   pages (activity feed, ACP inspector, escrow monitor, `agent_*` playground,
   MCP catalogue) over real S4-core-P07 GraphQL + agent RPC data; shared
   `tools/web-kit/ts/` config/i18n/UI primitives extracted from the explorer
   (snapshots unchanged), shared design tokens, 100 % en/ru/zh i18n, 0 critical
   axe findings. The indexer now stores handler-verified decoded ACP envelopes
   and authoritative AI-P08 lifecycle states (including the height-swept
   `Timeout`) with `INDEXER_FORMAT_VERSION=2`; `agent_getActivity` and GraphQL
   `agentActivity` gain a kind filter and full live rows, and
   `escrowLifecycle`/`escrowLifecycleUpdates` expose the state machine. The
   playground signs session challenges in-browser with pinned `@noble/curves`
   and `@noble/hashes` (RFC 6979 + blake3), keeps tokens in memory only and
   requires explicit confirmation for write methods. `tests/agent_console_e2e.rs`
   drives two real agents through negotiate/task/settle/revoke/timeout and
   records the responses as the TS golden fixture; new `agent-console-web` CI job.
   Lifecycle records are not reorg-reverted (node store semantics), sponsor
   methods remain typed `-32601`. Node is not on the developer host PATH:
   build/test/axe were run with the portable Node 22.23.5, while `npm ci`/audit
       and artifact upload remain CI-authoritative (FBPs in `docs/spec/agent_console.md` §6).
- **Faucet web UI + documentation website** (S4-ui-P03): `tools/faucet/web/` —
   a SolidJS/Vite SPA over the S4-core-P06 REST backend with a runtime
   `faucet-config.json` (no hardcoded origin), human-readable mapping of all
   stable faucet error codes, a provider-agnostic captcha seam (hidden in
   devnet, honest `captcha unavailable` when unconfigured), limit/status
   cards, txid + explorer deep link with an explicit `pending` marker,
   en/ru/zh parity and an axe 0-critical gate (16 vitest tests). ADR-0036
   Amendment B fixes mdBook 0.4.52 as the docs generator and one Pages
   deployment for everything: `docs-site/generate.py` (stdlib, deterministic)
   emits 15 chapters incl. auto-generated ADR/SCIP indexes, API reference from
   `rpc_api.md`/`explorer_api.yaml` and the MCP catalogue from
   `sdk/catalog/catalog.json`, plus `check_links.py` and `check_snippets.py`
   gates. EN-primary with partial ru/zh quickstarts (explicit banner).
   `.github/workflows/pages.yml` now stages docs at `/` and the three SPAs at
   `/explorer/`, `/console/`, `/faucet/` into a single artifact; `ci.yml` adds
   the `faucet-web` job, docs gates and the two Rust e2e gates
   (`tests/faucet_explorer_e2e.rs`, `tests/docs_quickstart_smoke.rs`).
       FBPs in `docs/spec/faucet_web.md` §8 / `docs/spec/docs_site.md` §8.
- **Design system 2.0 — single source for egui + web** (S4-ui-P04): `assets/design/tokens.toml` v2 now carries semantic roles; `tools/web-kit/gen_tokens.py` generates both `tools/web-kit/tokens.css` and `crates/strangecoin-ui/src/tokens_generated.rs`, so hand-coded palette duplication in `tokens.rs`/`theme.rs` is gone. `assets/design/i18n/{en,ru,zh}/*.ftl` + `key_map.toml` generate the existing Fluent catalogs and all three web JSON catalogs byte-identically. One AA test (`tests/token_contrast.rs`) checks the same pairs from the TOML for both renderers; `tests/token_codegen.rs` snapshots generated output; `check_token_duplicates.py` and CI job `design-system` enforce no duplicate literals and 100 % en/ru/zh parity.    Web focus/keyboard DOM checks added to all three SPAs, manual checklist in `docs/spec/ui_professional.md` §7.4.2 (v2.0). ADR-0031 Amendment G / ADR-0036 Amendment B. At this prompt the tag was not yet set (FBP10); closed by S4-VER-P02.
- **Agent JSON-RPC surface** (AI-P04): `crates/strangecoin-api/` with 12
  `agent_*` methods, session/challenge auth and permission matrix. Honesty
  note: several methods still return hard-coded data and are not yet wired
  into the node — the UI-P05 adapter therefore derives activity from local
  chain state and marks indexer-backed rows as stubs. `agent_getActivity` is
  no longer hardcoded: S4-core-P07 replaced its fixture with a typed
  `ActivityIndex` data source (typed error when no indexer is wired). AI-P06
  completed the closeout by wiring the server into the node and deleting all
  fixture branches (`docs/spec/agent_integration.md` v1.2).
- **HD wallet** (S4-core-P02): `crates/strangecoin-wallet/` — BIP-39 mnemonics
  (12/24 words, English + vendored Trezor Russian wordlist), BIP-44
  `m/44'/1234'/...` derivation with xpub watch-only support, AES-GCM/PBKDF2
  keystore import/export-xpub/change-password, offline CLI signing, and a
  feature-gated Ledger HID transport (CI mock only; no physical device
  verified). Draft registration in `docs/SLIP44-registration.md`, pins in
  ADR-0028 Amendment A; e2e proof via `tests/cli_wallet.rs`
  (`--send --sign` → `eth_sendRawTransaction`).
- **Developer SDK** (S4-core-P03): `crates/strangecoin-sdk/` +
  `crates/strangecoin-cli/` (`cargo strangecoin new|test|deploy|verify|fuzz`).
  Async `RpcClient` covers every `eth_*`/`sc_*` read plus WS subscriptions;
  `Wallet`/`InMemorySigner` sign locally over the P02 HD keystore;
  `ContractFactory` deploys/calls/verifies via `eth_getCode` + blake3;
  `contract_abi!` + `generate_rust_client` provide macro-driven ABI tooling;
  `devnet_core` runs contracts in-process with an injected timestamp (no node,
  deterministic). Honest limitations: WAT template instead of an unverified
  Rust→wasm32 binary path, `fuzz` reports missing cargo-fuzz instead of faking
  a run. `docs/spec/sdk.md` records all eight FBPs.
- **Local devnet** (S4-core-P04): `sc devnet start|mine|fork` — an isolated
  regtest node with only a loopback JSON-RPC listener, 10 deterministic DEVNET
  ONLY accounts × 1000 SC, instant mining (`sc_devnetMine`, timestamp =
  height × 1s) and commitment-verified fork-from-snapshot (network_id 3 only).
  Shared `devnet_core` logic in the root crate + SDK wrapper; `sc` is a thin
  binary alias. Honest limits: no `--automine`, no mainnet/testnet fork, no
   Docker verification. `docs/spec/devnet.md`, `tools/devnet/`.
- **Explorer backend** (S4-core-P05): opt-in read-only REST surface
  (`crates/strangecoin-api/src/explorer/`, `[explorer]` loopback listener on
  8547) with `/api/v1/{blocks,txs,addresses,contracts,events,search}` and
  deterministic cursor pagination, rate limiting and CORS allowlist. Search
  by txid/hash/height uses O(1) S3-P09 indices; without the S4-core-P07
  indexer, address search is a bounded scan and events/receipts are tip-only —
  all gaps are marked in responses, not fabricated. OpenAPI contract
  `docs/spec/explorer_api.yaml`, FBPs in `explorer_api.md`, runbook in
  `tools/explorer/backend/`.
- **Testnet faucet** (S4-core-P06): standalone `faucet` service (`src/faucet/`
  + `tools/faucet/`) with a dedicated HD hot wallet, `POST /fund` /
  `GET /status` on loopback, UTC-day 1 request/IP + 1 request/address quotas
  in a persistent RocksDB store, server-side captcha with an honest dev flag,
  a balance-floor alert, and `faucet fund-agent --count N` (JSONL agent
  keystores for AI-P05). Testnet/regtest only — mainnet config fails closed.
  Contract and FBPs: `docs/spec/faucet.md`.
- **Indexer + GraphQL** (S4-core-P07): `crates/strangecoin-indexer/` indexes
  blocks, txs, contract events and **real agent activity** (ACP messages via
  a new net observer, one-signature batches, faucet fundings) in a separate
  RocksDB (ADR-0024 Amendment B — node `SCHEMA_VERSION` untouched). Ingestion
  is EventBus-driven with idempotent reindex and S3-P09 Phase A/B reorg
  rollback; opt-in `[indexer]` GraphQL listener (default 8550) exposes queries
  and WS subscriptions via pinned `async-graphql =7.0.17`. `agent_getActivity`
  now reads the index through `ActivityIndex` and fails closed with a typed
  error when no indexer is available — the hardcoded AI-P04 fixture is gone.
  Declarative TOML subgraph mapping; deviations in `docs/spec/indexer.md` §8.
- **Professional UI** (UI-P01..UI-P05): `crates/strangecoin-ui/` — design
  tokens/themes, 14 components, i18n (en/ru/zh, 254 keys), deterministic WCAG
  AA gate, and 5 screens (Wallet, Dashboard, Tx Detail, Agent Activity,
  Settings) over headless backend seams with in-process adapters.
- **Strangler closeout** (UI-P05): `src/gui/` no longer contains the legacy
  demo wallet or migration phases — `GuiApp`/`StranglerLauncher` is a thin
  launcher owning the auth gate, event receiver and backend wiring.
- **a11y**: all 5 screens gated in light and dark by
  `cargo test -p strangecoin-ui --features a11y-audit`; manual WCAG review
   items recorded per screen in `docs/spec/ui_professional.md` §7.4.1.
- **Indexer** (S4-core-P07, 2026-12-03): `crates/strangecoin-indexer/` —
  EventBus-driven RocksDB index + GraphQL, reorg rollback, real ACP/batch/faucet
  activity behind `agent_getActivity`; `docs/spec/indexer.md`.
- **Metrics** (S4-core-P08, 2026-12-03): opt-in `[metrics]` (`enabled=false`,
  port 9595) Prometheus `/metrics` exporter with peer/mempool/chain/storage/RPC/
  MCP/ACP series, EventBus counters, opt-in `metrics-otel` tracing bridge and a
  Grafana stub; `docs/spec/metrics.md`. Honest markers: `faucet_available=0`
  (separate process), `tip_lag_available=0`, `indexer_available=0` without the
     indexer. No consensus path or wall clock was added.
- **Agent SDK** (`[AI-P05]`, 2026-12-04): Rust `AgentWallet` / `McpClient` /
  `AcpClient` / `AgentClient` in `crates/strangecoin-sdk/`, TypeScript package
  `sdk/typescript/` (`ts-rs =12.0.1` generated types, npm install without Rust
  toolchain) and pure-Python package `sdk/python/` (LangChain/AutoGen/CrewAI
  lazy wrappers); `cargo strangecoin agent devnet` one-command regtest funding;
  cookbook in `examples/agent_cookbook/` and
  `tests/agents_three_party.rs::three_agent_acp_chain_settle` (A→B→C, two
  escrows settled on-chain). ADR-0028 Amendment B fixes the language choices;
  the AI-P08 gate deviation and the one-chain/N-agents devnet scope are
  recorded there as explicit FBPs. Sponsored tx and TS/Python ACP relay stay
     typed stubs — no fabricated results.
 - **Live agent RPC** (`[AI-P06]`, 2026-12-04): opt-in `AgentApiServer` on
   loopback `:9002` (`[rpc] agent_enabled`) with 14 live `agent_*` methods;
   two-step challenge/signature session auth with height-based TTL persisted
   in the node's RocksDB `meta` CF, `none`/`node_seed` signer modes (no config
   secrets), real signed `BatchExecutor` submissions, read-only VM cost
   estimates and indexer-backed `agent_getActivity` (typed `-32017` without an
   index). All AI-P04 fixture returns removed; `agent_sponsorTx` stays a typed
   Stage 5 stub. ADR-0028 Amendment C; spec v1.2; `tests/agent_rpc.rs`.
  - **MCP hardening** (`[AI-P07]`, 2026-12-05): production hardening of
    `crates/strangecoin-mcp/` — cursor pagination for `chain://block/{h}` and
    `subscribe_events` history (bounded by `[mcp] max_page`, default 64),
    signed `-32030 TooLarge`/`-32029 RateLimited`, live EventBus frames capped
    at 64 events with a bounded height-keyed history and resubscribe hints,
    and fail-closed session auth for `submit_tx` on **both** transports via
    the AI-P06 `SessionAuthorizer` seam. Determinism audit + extended
    `mcp_determinism` fuzz arms (`9→11`); `docs/spec/mcp_server.md` v1.2,
    ADR-0029 amendment 13, threat model v3.4 (`V-MCP-01/02`). The `mcp-cli`
    reference round-trip remains env-gated — no `uvx` in CI (FBP in spec §9.1).
- **Housekeeping + ops** (`[S4-res-P04]`, 2026-12-08): the legacy EOA keystore
   and Ed25519 node identity moved out of `src/wallet.rs` into
   `crates/strangecoin-wallet/` (`legacy` + feature-gated `node_identity`
   modules); the monolith imports the crate directly (no re-export shim) and
   maps `WalletError` to the historical `ConfigError` string at its boundary.
   The LevelDB migration window is closed: `rusty-leveldb`, the
   `legacy-migrate` feature/example/reader and feature-gated migration tests are
   removed; `tests/address_migration.rs` now seeds RocksDB fixtures directly
   and `tests/legacy_leveldb_guard.rs` covers the retained fail-closed guard.
   Adds a multi-stage non-root `Dockerfile` with RPC healthcheck, a root
   `docker-compose.yml` profile (node + devnet + faucet + in-process explorer,
   indexer, metrics), `docs/ops/` runbook + systemd unit (CI-checked via
   `docker compose config` and `systemd-analyze verify`), and a `dry_run`
   dispatch input for a no-publish release sign rehearsal.

### Breaking changes (pre-mainnet; после тега `v3.0.0-stage3` — только через SCIP + activation height)

- **`src/gui/` API removed**: `WalletApp` and `MigrationPhase` no longer exist;
  use `gui::GuiApp` / `StranglerLauncher` and the `strangecoin-ui` crate types.
- **Legacy demo UI removed** (no rollback phase switch); operator launch always
  uses the professional UI.
- **Stateless witness wire v2**: canonical witness format bumps from
  `WITNESS_FORMAT_VERSION=1` to `2` (storage-sibling proofs + code preimages).
  Version 1 bodies remain readable but cannot verify contract blocks; peers
  negotiate v2 via `Capability::WitnessV2` and new tags `0x17/0x18`. A light
  client built for v1 must be upgraded before it can verify Create/Call
   blocks. Pre-mainnet breaking change; after mainnet freeze any further
   witness-format change requires a SCIP + activation height.
 - **JSON-RPC surface**: the node now serves `eth_*`/`sc_*` on opt-in `[rpc]`
   (`/rpc` HTTP, `/ws` subscriptions) and `agent_*` on opt-in
   `[rpc] agent_enabled` (`:9002`); `agent_acpSend` is additionally available
   on `:8545`. Legacy clients that assumed no listener, or an unauthenticated
   write tool, must be updated: write tools require a session and node-side
   signing is off by default (`eth_sendTransaction` → `SigningNotSupported`,
   replayed raw tx → `-32042`). Historical calls/receipts are typed
   `-32044`/tip-only rather than silently faked.
 - **Config keys**: new opt-in tables `[rpc]`, `[mcp]`, `[explorer]`, `[indexer]`,
   `[metrics]`, `[acp]`, `[ui]`, `[sync]` (`snapshot_*`, `witness_*`,
   `witness_v2_enabled`), `[node] mode` plus `rate_limit_per_type.acp_*` /
   `get_snapshot` / `snapshot_chunk` / `get_witness` / `witness`. The removed
   `storage.engine` key is ignored with a stale-key warning (S3-P08/S4-res-P04).
 - **Wallet module path**: `strangecoin::wallet::Wallet` is gone; import
   `strangecoin_wallet::Wallet`. Keystore file format and error strings are
   unchanged (`From<WalletError>` maps to `ConfigError` at the node boundary).
- **LevelDB migration window closed**: the `legacy-migrate` feature,
   `migrate-leveldb` example and `tests/common/legacy_reader.rs` no longer
   exist. Operators with an unconverted `<exe_dir>/blockchain_db_{port}`
   directory must convert with **v3.0.x tooling before upgrading to 4.0.0**;
   the node still fails closed with that message and leaves the directory
   untouched. No storage format or consensus rule changes.

### Verification and closing notes

- **Stage 4 closed**: all 23 prompts done (core P01..P08, AI-P01..P09,
  UI-P01..P05, web `S4-ui-P01..P04`, residual `S4-res-P01..P04`) plus both
  verification tracks. DoD 20/20 and honesty gates — `docs/stage4/STAGE4_SUMMARY.md`;
  invariants 30/30 — `docs/stage4/INVARIANTS_ENFORCED.md` (S4-VER-P01 `431fb98`,
  160 suites / 1453 passed / 0 failed). A fresh full test re-run in S4-VER-P02 was
  interrupted by the Windows GNU link budget (no code change; `cargo check --workspace`
  green) — documented FBP, §3.2 of the summary; CI remains authoritative.
- **MCP write tools require a session token on stdio too** (AI-P07) — clients
  that called `submit_tx` without an AI-P06 session now get a typed `-32002`;
  `call_contract` stays read-only and anonymous.
- **Production ACP settlement** is live (`RealEscrowVault`, AI-P08);
  `NoopEscrowVault` is test/fuzz-only (ADR-0030 Amendment A).
- **TypeScript SDK / web**: vitest and axe ran locally with portable Node
  22.23.5 (21/27/16 tests, 0 critical); `npm ci`, `npm audit` and Pages deploy
  remain CI-authoritative (FBP11 precedent).
- **Stage 5+**: paymaster full impl (`sponsor_tx` remains a stub), fee market,
  Account Abstraction; mobile UI; Go/Java/C++ SDK; ACP-over-gossip relay;
  connected-MCP/agent session registries remain explicitly unavailable.
- **Ops smoke not locally verified**: `docker compose up` (no Docker daemon on
  the dev host), `systemd-analyze verify` (no systemd) and the release
  `dry_run` dispatch / cosign verification (no `gh` CLI or signing identity)
  are CI-only; compose syntax and the systemd unit are checked in CI job
  `ops-artifacts` (FBP10 — see `docs/ops/release.md`).
- **Release assets unverified (explicit FBP)**: 6 platform binaries,
  `SHA256SUMS.txt`, cosign signatures and SLSA provenance require a hosted
  `release.yml` run; no dispatch or run-id exists from the development host
  (`docs/stage4/STAGE4_SUMMARY.md` §6). Tag immutability and sign-retry
  hardening are in place (BF-S3-P05); `v4.0.0-stage4` is annotated and
  immutable — hotfixes use `v4.0.x`, never a retag.

---

## 3.0.5 — stage3 tag hygiene (BF-S3-P06)

**Status**: Unreleased / post-`v3.0.0-stage3` process fix (BF-S3-P06)
**Date**: 2026-11-30
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P06

### Что сделано

- **Решение B (pragmatic amnesty)**: тег `v3.0.0-stage3` остаётся на фактическом
  target на origin — `23f4641` (tag object `a653a0d…`, ретаг 2026-11-19;
  исходный target `89dd756`). Возврат тега на `89dd756` отклонён: GitHub
  Release уже опубликован (id `451675464`), dev-теги указывают на `23f4641`,
  а BF-S3-P05 зафиксировал иммутабельность stage-тегов (`preflight` в
  `.github/workflows/release.yml`).
- **`docs/stage3/TAG_RESOLUTION.md`**: полный список 37 коммитов между
  `89dd756` и `23f4641` с хешами и категориями, амнистия гейта
  `prompt-stage3.md` §8.3 #1 (UI-P01/UI-P02-A/B/C + AI-P02/AI-P03 попали
  в target тега), расхождение с ожидавшимся в промпте wasmtime-bump'ом
  (фактические bump'и датированы до `89dd756`).
- **Документация согласована с фактическим target'ом**:
  `docs/stage3/STAGE3_SUMMARY.md` §1/§7/§7.1, `AGENTS.md` (Active Stage,
  Stage 4 Dependency Map gate #1, Common Gotchas, Important Files).

### Ограничения

- Тег не перемещался и не пушился; полный зелёный release-прогон с 6 бинарями
  и cosign — вне локальной верификации (прецедент BF-S3-P05, §7.1).
- Локальный тег-объект `72015bc…` остаётся устаревшим; авторитетный target —
  запись на origin (`a653a0d…` → `23f4641`).

---

## 3.0.4 — witness build cascade (BF-S3-P04)

**Status**: Unreleased / post-`v3.0.0-stage3` bugfix (BF-S3-P04)
**Date**: 2026-11-29
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P04

### Что сделано

- `BlockchainFacade::build_witness_for_block` больше не делает безусловный
  O(height) replay: pre-state восстанавливается откатом `state_history`
  pre-apply-дельт (один height для tip, bounded window внутри retention),
  с проверкой восстановленного root против root'а родителя. Полный replay
  остаётся fallback'ом для глубокой истории и дыр в истории
  (pruning/migration/несохранённые блоки) — fail-closed, без подмены pre-state.
- Граница окна уточнена: `height > tip − retention_blocks` (строки на cutoff
  уже удалены sweep'ом S3-P12); archival-режим использует историю на любой
  глубине ≥ `chain_base`.
- `#[doc(hidden)]` диагностический API `WitnessBuildMode` /
  `build_witness_for_block_with_mode` с детерминированными счётчиками
  (`WitnessBuildStats`) — для проверки байт-эквивалентности путей и того,
  что fresh/windowed не ре-исполняют блоки.
- Core: `touched_addresses` открыт как общий источник touched-множества для
  witness и `state_history`-отката; wire-формат не меняется
  (`WITNESS_FORMAT_VERSION = 1`).
- **Тесты**: `tests/witness_path_equivalence.rs` — 300 блоков, байт-эквивалентность
  Fresh/Windowed/Replay, micro-assert по счётчикам, deep-history fallback и
  archival-путь; существующие e2e light-client тесты без изменений.

### Breaking changes

- Нет: добавление pub-типов (`WitnessBuildMode`, `WitnessBuildStats`) и метода
  обратно совместимо; wire/консенсус-форматы не тронуты.

### Проверка

- `cargo check --workspace` — green; `cargo fmt --all -- --check` — green;
  `cargo clippy -p strangecoin -p strangecoin-core --all-targets -- -D warnings`
  с `-A` на 3 pre-existing lint'ах в не тронутом `src/api/mod.rs` — green.
- `tests/witness_path_equivalence.rs` — 2/2, `tests/stateless_light_client.rs` —
  4/4, core `tests/witness.rs` — 25/25, `tests/balances_gate.rs` — 2/2 green.
- Полный `cargo test --workspace -j 2`: первый прогон дошёл до
  `tests/balances_gate.rs` (все предыдущие suite зелёные), gate упал на двух
  новых строках прямой мутации `balances` в facade — перенесено в
  `state_cache.rs` (whitelisted слой, BUG-S0-022/S1-P12), после чего gate и
  все затронутые suite зелёные. Повторный полный прогон **не завершён**: на
  этом Windows-хосте `-j 2` перелинковывает ~70 test-exe ≈2 ч и был остановлен;
  статус полного workspace-прогона — «не верифицировано цельным прогоном»,
  причина — время/линковка, а не падение тестов.

---

## 3.0.4 — release verification follow-up (BF-S3-P05)

**Status**: Unreleased / post-`v3.0.0-stage3` process fix (BF-S3-P05)
**Date**: 2026-11-30
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P05

### Что сделано

- `docs/stage3/STAGE3_SUMMARY.md` §7.1 заполнен фактическими данными GitHub
  REST: последний run `v3.0.0-stage3` — **#14 / `44571036571`, `failure`**
  (2026-11-19); 6 сборок, `aggregate-hashes` и SLSA зелёные, упал
  `Sign artifacts` (exit 1), `Create Release` пропущен. GitHub Release
  существует (stable), но содержит только `multiple.intoto.jsonl` — без
  бинарей, `SHA256SUMS.txt` и cosign-подписей. Зелёного v3-прогона нет;
  это явно помечено как «не верифицировано + причина» (логи job требуют
  токен, артефакты истекли, `gh` на хосте отсутствует).
- `release.yml`: Guard иммутабельности stage-тега (`preflight`: peeled-SHA
  тега на origin против целевого commit; override `inputs.allow_retag=true`
  только для явного `workflow_dispatch`); `continue-on-error` для ячеек
  матрицы с `allow_failure:true` (раньше ключ был инертным); диагностика
  и один retry в `sign` (без подавления ошибки); `notify-failed` теперь
  реагирует и на отказ guard'а.
- Retag-отступление зафиксировано cross-link'ом: `v3.0.0-stage3`
  перетагирован 2026-11-19 → `23f4641` (tag object `a653a0d…`),
  оригинальный target `89dd756`; источник —
  `docs/release-retag-v3.0.0-stage3.md`.

### Оговорки

- Полный зелёный release-прогон с 6 бинарками + `SHA256SUMS.txt` + cosign
  требует внешнего CI-запуска после починки `sign`; в этом коммите не
  выполнялся. Верификация `cosign verify-blob`/`slsa-verifier` локально
  невозможна (утилиты и подписанные артефакты отсутствуют).
- Изменения только в workflow/dok; консенсус и storage-форматы не затронуты.

---

## 3.0.3 — explicit stateless contract-block semantics (BF-S3-P03)

**Status**: Unreleased / post-`v3.0.0-stage3` bugfix (BF-S3-P03)
**Date**: 2026-11-29
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P03

### Что сделано

- **Вариант B (fail-closed)**: `verify_block_stateless` отклоняет блок с любой
  `Transaction::Create`/`Transaction::Call` типизированной
  `CoreError::ContractBlockUnsupported` **до** проверки witness — light client
  не может принять контрактный блок как stateless-верифицированный. Facade
  маппит ошибку в `InvalidBlock` с подсказкой «full-node replay».
- Wire-формат witness не меняется (`WITNESS_FORMAT_VERSION = 1`); `build_witness`
  по-прежнему строит пруфы для контрактных блоков (нужен только pre-state).
- **Семантика зафиксирована** в module-docs `state/witness.rs`, doc-комментарии
  `verify_incoming_block_with_witness`, `STAGE3_SUMMARY.md` §6/§6.1 и
  `RESIDUAL_RISKS_STAGE4_PLUS.md` §1: VM-исполнение stateless (вариант A —
  storage-sibling proofs + `WITNESS_FORMAT_VERSION=2`) — residual Stage 4+.
- **Тесты**: core witness suite — 3 новых (Call/Create typed reject +
  приоритет type-guard над битым witness); `tests/stateless_light_client.rs` —
  e2e с реальным WASM-деплоем (typed reject на light-пути и facade, legacy
  transfer-сценарии без регрессии).

### Breaking changes (pre-mainnet)

- Новый вариант `CoreError::ContractBlockUnsupported` в публичном API
  `strangecoin-core`; маппинг добавлен в `StrangecoinError`. После mainnet
  freeze такие изменения API — только через SCIP + activation height.

### Проверка

- `cargo test -p strangecoin-core --test witness` — 25/25 green;
  `cargo test -p strangecoin --test stateless_light_client` — 4/4 green.
- `cargo check --workspace` — green; `cargo fmt --all -- --check` — green.
- `cargo clippy -p strangecoin-core --all-targets -- -D warnings` — green;
  root с `-A` на 3 pre-existing lint'ах в не тронутом `src/api/mod.rs`
  (прецедент BF-S3-P01) — green.
- Workspace-регрессия чанками: `cargo test -p strangecoin` — 54 suite green,
  `cargo test --workspace --exclude strangecoin --exclude strangecoin-core` —
  53 suite green (включая `strangecoin-core` как отдельный пакет — 25 тестов
  witness suite); `0 failed`. Первый ориентировочный прогон был убит
  харнессом на ~5-й минуте посреди gcc-линковки (известный gotcha AGENTS.md),
  перезапуск detached с `-j 2` — зелёный.

---

## 3.0.2 — canonical binary Account codec (schema v2)

**Status**: Unreleased / post-`v3.0.0-stage3` bugfix (BF-S3-P02)
**Date**: 2026-11-28
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P02

### Что сделано

- **Канонический бинарный Account-кодек в pure core** (`strangecoin-core::encode_account` /
  `decode_account`): `[version=2][tag][balance BE][nonce BE]` + contract hashes
  (18 / 82 байта), golden-векторы, proptest round-trip, strict-негативы.
  Закрыто deviation S3-P07 (fixed-order `serde_json` в `state`/`state_history`).
- **`SCHEMA_VERSION` 1 → 2**: свежие БД пишут 2; версия 1 остаётся читаемой и
  переписывается один раз при открытии (`src/storage/upgrade.rs`) в том же
  атомарном `WriteBatch`, что и flip `meta.schema_version`; все остальные версии
  и некорректная длина по-прежнему fail-closed. `contract_storage` слоты остаются
  raw bytes (framing не вводится).
- **Snapshot format v2**: account body — тот же core-кодек, экспорт
  ре-канонизирует значения; старые `.scsnap` (v1) reject'ятся с понятным
  «regenerate snapshot»; `serde_json` удалён из `strangecoin-storage`.
- **Документы**: аменда ADR-0024 (Value encoding / schema v2) и ADR-0026
  (body encoding / format v2), уточнение инварианта #23 и V-46 (v1 — читаемое
  исключение), STAGE3_SUMMARY §4/§6.6.

### Breaking changes (pre-mainnet)

- Изменился формат значения аккаунта в БД и формат snapshot-файла; после mainnet
  freeze такие изменения — только через SCIP + activation height. Существующие
  v1-БД конвертируются автоматически при первом открытии одним атомарным
  batch'ом; v1 `.scsnap` нужно перегенерировать текущей нодой.

### Проверка

- `cargo test -p strangecoin-core --test account_codec` + `cargo test -p strangecoin-core` — green;
  `cargo test -p strangecoin-storage` — 44/44 green (incl. v1 guard, v2 snapshot forge/reject).
- `cargo test -p strangecoin --lib` + таргетированные suite
  (`account_codec_migration`, `snapshot_sync`, `per_block_writes`, `indices`,
  `pruning`, `mempool_persistence`) — green; legacy-нога
  (`--features legacy-migrate --test leveldb_migration --test address_migration`) — green.
- `cargo check --workspace` / `cargo fmt --all -- --check` — green.
- Полный `cargo test --workspace` на Windows-хосте был прерван после ~45 мин
  на параллельной линковке тест-бинарей (известный gotcha AGENTS.md); все
  затронутые изменениями suite прогонялись чанками и зелёные.

---

## 3.0.1 — post-tag follow-up: LevelDB reader out of runtime deps

**Status**: Unreleased / post-`v3.0.0-stage3` bugfix (BF-S3-P01)
**Date**: 2026-11-28
**Prompt**: `analytics/BUGFIXES-stage3.md` BF-S3-P01

### Что сделано

- **`rusty-leveldb` удалён из runtime-зависимостей**: перенесён в
  `[dev-dependencies]`; `legacy-migrate` выключен по умолчанию и включает
  только dev-only tooling + feature-gated тесты.
- **Конверсия стала явной**: авто-миграция при открытии БД убрана;
  legacy-директория (`<exe_dir>/blockchain_db_{port}`) отвергается
  fail-closed с командой
  `cargo run --example migrate-leveldb --features legacy-migrate -- <legacy> <storage.path>`.
  Успешная конверсия по-прежнему оставляет `.leveldb.bak` и проверяет
  все blob'ы до записи.
- **Reader + фикстуры**: `tests/common/legacy_reader.rs` (dev-only);
  write-side (`LegacySnapshot` → `migrate_snapshot_to_rocksdb`, `probe_rocks`)
  осталась в `src/storage/migrations.rs`.
- **`secp256k1` feature `rand-std`**: bare `rand` заменён на `rand-std` —
  без `rusty-leveldb` в default-графе пропало feature-unification
  `rand/std` (getrandom), необходимый для `OsRng` в wallet/test_support.

### Breaking changes (pre-mainnet)

- Ноды с неконвертированной legacy-БД должны выполнить tooling-команду
  вручную до запуска; автоматической конверсии больше нет.

### Проверка

- `cargo tree --edges no-dev -i rusty-leveldb` — пусто; `cargo tree -i rusty-leveldb` — только dev-рёбра.
- `cargo test -p strangecoin --features legacy-migrate --test leveldb_migration --test address_migration` — green.

---

## 3.0.0 — RocksDB storage + stateless validation + pruning + snapshot sync

**Status**: Complete (tag `v3.0.0-stage3` — annotated, ставится этим коммитом; release pipeline run — §`docs/stage3/STAGE3_SUMMARY.md` §7: REST-верификация после push; `gh` CLI не установлен на Windows-хосте — прецедент FBP11)  
**Date**: 2026-11-16  
**Prompts**: S3-P01..S3-P15 (`analytics/prompt-stage3.md`)

### Что сделано

- **ADRs**: ADR-0024 (storage schema + StorageEngine trait — аменда ADR-0008), ADR-0025 (state pruning height-window + archival mode + SCIP-path), ADR-0026 (snapshot sync format — commitment-verified, file-based).
- **`crates/strangecoin-storage/` создан** (S3-P04): workspace member, feature `rocksdb` default-on; pins `rocksdb = "=0.25.0"`, `rusty-leveldb = "=4.0.0"` (optional; в 3.0.1/BF-S3-P01 → dev-deps), `lru = "=0.19.0"`.
- **Schema v1** (S3-P05): `SCHEMA_VERSION=1`, `KeyPrefix` index-subspace tags, BE key constructors (pure, proptest-covered).
- **RocksDbEngine** (S3-P06): 7 column families, schema-version guard fail-closed (mismatch → `StorageError::SchemaVersion`, без auto-upgrade), атомарный WriteBatch, sorted prefix-iter, flush всех CF на Drop.
- **Monolith-миграция** (S3-P07): per-block incremental saves (common-ancestor + diff), mempool CF put/delete, `state_history` pre-apply capture, `[storage] path` config wiring.
- **One-shot LevelDB→RocksDB миграция** (S3-P08): parse-all fail-closed → temp + atomic rename; legacy `blockchain_db_{port}` переименовывается в `.leveldb.bak` (rollback, никогда не удаляется); `storage.engine` config-key / `LeveldbError` / `legacy.rs` удалены; `rusty-leveldb` → optional default-on feature `legacy-migrate` (read-only legacy reader; в 3.0.1/BF-S3-P01 reader переведён в dev-deps, авто-миграция убрана).
- **O(1) индексы** (S3-P09): `txid→(height,index)`+raw, `hash→height`, `contract→storage_root` кэш; reorg Phase A deletes → Phase B puts + legacy backfill; facade point-get lookups (`tests/indices.rs`).
- **Performance + crash-recovery** (S3-P10): batch microbench ratio **719.7x** локально (37.8s sequential×1000 put+flush vs 52.6ms один write_batch+flush — DoD ≥10x; CI-time не верифицируемо локально); kill-sweep crash-suite `k∈{0,1,5,50}` (атомарность batch'ей + stale-LOCK auto-release); `CachedEngine` LRU + `[storage] block_cache_capacity`.
- **Stateless validation** (S3-P11): canonical witness codec `WITNESS_FORMAT_VERSION=1` (sorted-by-address proofs, golden vector) + facade `build_witness_for_block` / `verify_incoming_block_with_witness` + light-client e2e (`tests/stateless_light_client.rs`). **Wire-интеграция witness в strangecoin-net — Stage 4+ residual.**
- **State pruning** (S3-P12): height-window sweep `state_history` + expiry markers + archival no-op; `[pruning]` / `[node] mode` config; adopt-path trigger (`tests/pruning.rs`).
- **Snapshot sync** (S3-P13): file-based export/import + 4-step commitment verification fail-closed (blake3 checksum → network_id → state-root recompute → tip hash + window linkage), `NotFreshDatabase` guard (`tests/snapshot_sync.rs`).
- **Invariants**: **26/26 enforced** (22 baseline Stage 0-2 regression + #23 schema-version guard, #24 crash atomicity, #25 snapshot commitment, #26 pruning boundary) — `docs/stage3/INVARIANTS_ENFORCED.md` (S3-P14).
- **Threat model**: V-43 (snapshot forging) / V-44 (withholding) / V-45 (witness forgery) / V-46 (RocksDB crash divergence) / V-47 (pruning replay) — `docs/stage3/THREAT_MODEL_STAGE3.md` + `docs/security/THREAT_MODEL.md` **v3.3** (S3-P14); residuals — `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`.
- **DoD verification**: `docs/stage3/STAGE3_SUMMARY.md` — 11/11 критериев ROADMAP3 Этап 3 ✅ (S3-P15).
- **Version**: root + `strangecoin-core` → **3.0.0** (witness codec); `strangecoin-storage` 0.1.0 (первый release, unchanged), `strangecoin-vm-wasm` 0.2.0, `strangecoin-net` 0.1.0 — без изменений.

### Breaking changes (pre-mainnet; после тега `v3.0.0-stage3` — только через SCIP + activation height)

- **Storage format v1**: пер-блочная RocksDB-схема (7 CF, `SCHEMA_VERSION=1`) вместо LevelDB JSON-блобов — прямое чтение старых БД невозможно (только авто-миграция при первом открытии).
- **LevelDB engine удалён**: `storage.engine` config-key удалён (leftover-ключ в старых config.toml игнорируется + warn при `Config::load`); `rusty-leveldb` больше не runtime-engine (optional `legacy-migrate` reader; с 3.0.1/BF-S3-P01 — только dev-deps).
- **Storage path default**: `./data/rocksdb` (`[storage] path`); исторический `<exe_dir>/blockchain_db_{port}` используется только как источник авто-миграции.
- **Stateless witness wire**: новый canonical формат `WITNESS_FORMAT_VERSION=1` (sorted-by-address proofs) — witness, построенный старым кодом, отвергается fail-closed decode.

### Not in this change

- **SCIP-gated**: Verkle trie (ADR-0006 amendment), state expiry (ADR-0025), receipts prune, contract-storage prune, state rent, Erlay full minisketch (`impl_id=1`) — см. `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`.
- **Stage 4+**: wire snapshot sync (GET_SNAPSHOT P2P), wire witness в gossip/sync, SDK, devnet, indexer, explorer, JSON-RPC eth_*, faucet, cargo-strangecoin, выпиливание dev-only reader (закрыто BF-S3-P01), HD wallets/Ledger, metrics/Docker/systemd.
- **Stage 5+**: Account Abstraction (ERC-4337), EIP-1559, threshold encryption mempool, fee market (инвариант #20).
- **Stage 6+**: K-framework, ZK-VM, external audit, TLA+ network protocol, Block-STM (Stage 3+/6).
- **Stage 7**: BLS12-381 + `bls_aggregate`, PoS/Casper, inclusion lists, validator ops.
- **Ops (не блокируют Stage 4)**: **BUG-S1-013** (PGP-key offline keygen), **BUG-S1-015** (offline genesis key air-gapped keygen), **SCIP-0001** (genesis key replacement — единственный блокер mainnet).

---

## 2.0.0 — production-grade P2P (Noise, gossip, compact blocks, Erlay, peer scoring)

**Status**: Complete (tag `v2.0.0-stage2` pushed; release pipeline run https://github.com/Reider85/strangecoin/actions/runs/40897214764 — success 13/13, artifacts published + SHA256 recorded in `docs/security/REPRODUCIBLE_BUILDS.md` §Verified Release Runs; cosign/SLSA blob verification — not run locally, причина: инструменты не установлены на Windows-хосте, pipeline jobs green — прецедент FBP11)  
**Date**: 2026-10-29  
**Prompts**: S2-P01..S2-P24 (`analytics/prompt-stage2.md`)

### Что сделано

- **ADRs**: ADR-0020 (Noise Protocol Framework), ADR-0021 (Erlay), ADR-0022 (peer scoring), ADR-0023 (rate limiting) — нумерация переименована с ROADMAP3-плана 0016..0019 (ADR-0016 занят Receipts Root in Block Header, Stage 1.5 FBP07).
- **`crates/strangecoin-net/` создан** (S2-P05): workspace member, feature `net` default-on; сеть перенесена из `src/network/*` (S2-P06, strangler pattern + re-export shim + trait `BlockchainView`/`EventSink` cycle break).
- **Noise Protocol Framework** (S2-P07..S2-P09): handshake XX (snow `=0.10.0`, 3 round trips), transport ChaCha20-Poly1305 (`encrypt_frame`/`decrypt_frame`, monotonic nonces, anti-replay, rekey), Ed25519 `node_id` auth (`keystore/node/`, детерминированные ephemeral-ключи из long-term seed через HKDF — чек-лист детерминизма).
- **HELLO + capabilities** (S2-P10): `MIN_PROTO_VERSION = 2`, network_id mismatch → drop.
- **Peer discovery** (S2-P11): hard-coded seed IPs + DNSSEC (hickory-resolver `=0.26.3`) + ADDR gossip + multi-source bootstrap (≥8 peers за ≤30s DoD).
- **Peer management** (S2-P12): `peer/{store,manager,pool}.rs` split, ban state machine (warn→temp→persistent в `network.json`), `connect_to_peer` = TCP+Noise+HELLO, per-IP-range Sybil cap.
- **Gossip** (S2-P13): INV/GET_DATA/TX/BLOCK/NOTFOUND, `GossipState` per-peer dedup, announce/broadcast.
- **Compact blocks BIP 152** (S2-P14): siphash short IDs, детерминированный nonce из block hash, fill-up из mempool.
- **Erlay reconciliation** (S2-P15): mincut sketches + fallback на INV; активная impl — documented capacity-bounded stub (`impl_id=0`; full minisketch-rs SCIP-gated).
- **Rate limiting** (S2-P16): token bucket per peer + per-message caps + violation window + ban threshold (ADR-0023).
- **Peer scoring** (S2-P17): 4-factor weighted formula + ban ladder + latency EWMA (ADR-0022).
- **Deprecated messages cleanup** (S2-P18): текстовый протокол `GET_BLOCKCHAIN`/`UPDATE_BLOCKCHAIN:` (legacy v0.8.6) вырезан из wire, `MessageClass::ChainGossip` снят; `InboundMessage::UnknownMessage` — forward-compat (неизвестный тип → log + ignore, никогда crash/бан). **Consensus/protocol-breaking** (mainnet не запущен; после тега `v2.0.0-stage2` — только через SCIP + activation height).
- **Async migration** (S2-P19): thread-fallback из `sync_engine::spawn` удалён (`tokio::spawn` only); production connection loop: Noise accept/dial, sync serving, gossip/compact/Erlay dispatch, rate-limit verdicts.
- **Shadow network tooling** (S2-P20): `shadow/{replay,compare}.rs` — `replay_blocks` + divergence detector, CLI `sc shadow replay` (Stage 6 prep).
- **Fuzzing harness** (S2-P21): 4 network targets (`noise_handshake`, `gossip_inv`, `compact_blocks_fill_up`, `erlay_reconciliation`) + CI matrix 9 targets × 600s.
- **Integration tests** (S2-P22): 6 новых файлов `tests/net_{noise_handshake,gossip,compact_blocks,erlay,peer_scoring,rate_limit_integration}.rs` + `tests/common/net_helpers.rs`.
- **Invariants**: **22/22 enforced** (3 расширены: #16 Noise framing, #17 rate limit + scoring, #22 release pipeline; #20 fee-split deferred Stage 5) — `docs/stage2/INVARIANTS_ENFORCED.md` (S2-P23).
- **Threat model**: V-1/V-2/V-14/V-15/V-17/V-24 mitigated — `docs/stage2/THREAT_MODEL_STAGE2.md`, `docs/security/THREAT_MODEL.md` v3.2 (S2-P23); residual risks — `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md`.
- **DoD verification**: `docs/stage2/STAGE2_SUMMARY.md` — 12/12 критериев ROADMAP3 Этап 2 ✅ (S2-P24).
- **Version**: root + `strangecoin-core` → **2.0.0**; `strangecoin-vm-wasm` 0.2.0 (unchanged — VM не трогался), `strangecoin-net` 0.1.0 (first release).

### Not in this change

- 2 ops-gate (**BUG-S1-013** PGP-key offline keygen, **BUG-S1-015** offline genesis key air-gapped keygen) — mainnet freeze gates, не код; **не блокируют** Stage 2/3/4 (regtest/devnet scope).
- **SCIP-0001** (genesis key replacement) — отдельный ops+code трек; после S2-P24 — единственный блокер mainnet.
- Stage 3 (RocksDB, Verkle, pruning, snapshot sync, Block-STM), Stage 4 (SDK/devnet/indexer/JSON-RPC/faucet), Stage 5+ (AA, EIP-1559, fee market), Stage 6 (audit, TLA+ network), Stage 7 (PoS, BLS) — см. `docs/stage2/STAGE2_SUMMARY.md` §4–5.

---

## 1.5.6 — release: tag v1.5.0-stage1.5 + release pipeline verified (S1.5-FBP11)

**Status**: Done  
**Date**: 2026-10-20  
**Prompts**: S1.5-FBP11 (`analytics/bugfixes-stage1.5.md`)

### Тег Stage 2/3/4 gate + верификация release-run

- **Tag**: annotated `v1.5.0-stage1.5` → `1f133c7` (создан и pushed 2026-10-18, tagger Reider85; verified через `git ls-remote --tags origin`). **Gate Stage 2 (network crate) / Stage 3 (RocksDB) / Stage 4 (dev-experience) открыт.**
- **Release pipeline verified** (2026-10-20, residual FBP11 закрыт): workflow run https://github.com/Reider85/strangecoin/actions/runs/39110855701 — **success, 13/13 jobs** (6 matrix builds linux/macos/windows × x86_64/aarch64 + `aggregate-hashes` + `sign` + `SLSA Provenance` ×4 + `Create Release`); release https://github.com/Reider85/strangecoin/releases/tag/v1.5.0-stage1.5 — 26 assets (6 бинарей, 6 `.sha256`, 6 `.cosign`, 6 `.cosign.pem`, `SHA256SUMS.txt`, `multiple.intoto.jsonl` SLSA L3).
- **Фиксация артефактов**: Actions run URL + 6 published SHA256 записаны в `docs/security/REPRODUCIBLE_BUILDS.md` §Verified Release Runs (procedure BUG-S1-001); Release section + verify-команды (`cosign verify-blob`, `slsa-verifier`) — в `docs/stage1.5/STAGE1_5_SUMMARY.md` §6.
- **Верификация через GitHub REST API** (публичный unauthenticated; `gh` CLI не установлен на хосте): run status/conclusions, job list, release inventory, `SHA256SUMS.txt` — сверены 2026-10-20.
- **Independent cosign/SLSA blob verification** — не верифицировано локально + причина: `cosign`/`slsa-verifier`/`gh` не установлены на Windows-хосте; pipeline-level `sign`/`SLSA Provenance` jobs green в том же ране. Verify commands зафиксированы в REPRODUCIBLE_BUILDS.md и STAGE1_5_SUMMARY.md §6.

---

## 1.5.5 — core: receipts_root в BlockHeader (S1.5-FBP07)

**Status**: Done  
**Date**: 2026-10-20  
**Prompts**: S1.5-FBP07 (`analytics/bugfixes-stage1.5.md`)  
**ADR**: ADR-0016 (`docs/ADR/0016-receipts-root-in-block-header.md`)

### Прореха: receipts не committed в header (Changelog 1.1.7)

- **Было**: receipts-сабтри (`receipts_subroot`/`prove_receipt`/`verify_receipt_proof`, S1.5-P14) жили в derived data без consensus-commitment — light client не мог верифицировать receipt без полного state (provable только локально пересчитанным root).
- **Стало**: `BlockHeader.receipts_root: [u8; 32]` — Ethereum-style отдельный commitment (решение (b) из спеки; fold в глобальный `state_root` отклонён — mixing concerns + слом ADR-0006 key space). Root = `receipts_subroot` (txid-keyed depth-256 SMT, proof-friendly), alias `state::receipts_root`.

### Wire/format (consensus-breaking, pre-mainnet)

- **FORMAT_VERSION 6 → 7**: canonical header encoding + `receipts_root` (32 байта после `state_root`), `HEADER_WIRE_LEN` 189 → 221. Бамп «locks» receipts-domain version byte, отложенный в S1.5-FBP05 (комментарий `serialize_receipt`).
- **Genesis hashes перегенерированы** (процедура BUG-S1-007, `cargo run --example print_genesis_hashes`): mainnet `0x0d400a…83cc`, testnet `0x710d83…b270`; `EXPECTED_*_GENESIS_HASH` (core/consensus.rs) + `genesis_hash`-строки в `genesis.json`/`genesis-testnet.json`.
- **Golden vectors перегенерированы** (`print_serialized_block`, literal hex): 5 block-векторов + 10 tx-векторов (только version byte) в `serialize_golden.rs` — 19/19.
- **Genesis-политика**: genesis-блоки (index == 0) хранят `receipts_root = [0;32]` (build-time constant, как `state_root` — `load_genesis` не исполняет блок); tolerance только для genesis. Light-client proofs против genesis header root вне скоупа (genesis trusted by pinned hash) — задокументировано в ADR-0016.

### Validation & production

- **`validate_and_apply`** (src/blockchain/block_executor.rs): после state_root check — пересчёт `receipts_root(new_state.receipts)`; mismatch → `InvalidBlock`; zero → reject past genesis (независимо от `allow_zero_state_root` — флаг ослабляет только state commitment).
- **Block production**: `mine_block_inner` и `create_grant_block` ставят реальный subroot из post-state receipts до PoW-цикла/seal; `load_genesis`/`regtest_genesis_block`/`create_genesis_block` — `[0;32]`.
- **Core surface**: `state::receipts_root(&[Receipt])` (alias `receipts_subroot`), re-export из `lib.rs`; `root_after` не менялся (account root отдельный).

### Тесты

- `tests/receipts.rs` +2: light-client (`prove_receipt` + `verify_receipt_proof` против **header-committed** root, без full state; tampered receipt → false); genesis zero tolerance + grant-block commitment.
- `tests/state_root.rs` +1: `tampered_receipts_root_is_rejected_by_the_second_node` (flip byte + reseal PoW → reject); `committed_chain`/`zero_root_chain` обновлены (real receipts_root; opt-in ослабляет только state).
- `tests/block_executor.rs` +1: `rejects_zero_receipts_root_when_commitment_required`; helper `with_receipts_commitment`; существующие success-тесты обновлены (zero receipts root теперь reject-ится past genesis).
- `tests/time.rs`, `tests/common/{mod,vm_helpers}.rs`: craft-хелперы ставят реальный receipts_root (`craft_child`, `commit_block`).
- ~60 site-объявлений Block/BlockHeader дополнены полем (tests/fuzz/examples; fuzz-таргеты — source-level, сборка CI-side).

### TLA+

- `docs/spec/consensus.tla`: поле `receipts_root` в Block, детерминированный fold `ReceiptsRootOf(txs)` (empty → 0, mirror genesis policy), invariant `ReceiptsRootMatch` в THEOREM; `consensus.cfg`: `MaxReceiptRoot = 3`, 10 invariants.
- **TLC PASS** (2026-10-20, tla2tools v1.7.4, JDK 21): 35,207 states / depth 6 / 10/10 invariants / 1/1 property; `ReceiptsRootMatch` покрыт на 35,207 states / 103,564 block instances (non-vacuous); state graph не вырос (receipts_root — функция txs). `docs/spec/README.md` обновлён.

### Verification

- `cargo test --workspace` green (включая новые тесты receipts/state_root/block_executor/time); `cargo clippy --workspace --all-targets -- -D warnings` green.
- Fuzz-таргеты исправлены source-level; сборка cargo-fuzz — CI-side (хостовое ограничение g++/libfuzzer, прежнее).

### Residual (Stage 2+)

- Receipts prune (старые receipts из сабтри) — Stage 3+; incremental SMT (per-touched-leaf recompute сабтри) — Stage 3+.
- Receipts domain FORMAT_VERSION — заперт на общей v7; будущие изменения layout receipts — SCIP после mainnet freeze.
- Regression-прогон 22 инвариантов после FBP01..FBP07 — S1.5-FBP08.

---

## 1.5.4 — core/state: lazy contract storage access (S1.5-FBP06)

**Status**: Done  
**Date**: 2026-10-19  
**Prompts**: S1.5-FBP06 (`analytics/bugfixes-stage1.5.md`)

### Клон contract_storage на каждый CallTx убран

- **Баг (Changelog 1.1.8)**: `apply_call`/`apply_create` делали deep-clone цепочного `State.contract_storage` в `ExecutionContext.storage` на каждый вызов — O(размер хранилища) на транзакцию; nested-фреймы усугубляли (`ctx.clone()` в `nested_call` клонировал карту ещё и на каждый child frame). Для контракта с 100K keys (~5MB) каждый call неприемлемо дорог.
- **`SharedContractStorage = Arc<RwLock<ContractStorageMap>>`** (`core/state/contract_storage.rs`): новый алиас; `State.contract_storage` и `ExecutionContext.storage` — оба этого типа. Сидинг фрейма = `Arc::clone` (O(1)); nested-фреймы наследуют хэндл через `ctx.clone()` бесплатно. Выбран `Arc<RwLock>` (не `Rc<RefCell>`, как в первоначальной формулировке промпта): `State`/`ExecutionContext` остаются `Send + Sync` — обязательно для многопоточного узла (tokio-воркеры, facade за `RwLock`). Poison → `into_inner()` (детерминированное восстановление).
- **Read-only во время исполнения**: база не мутируется, пока VM работает — `storage_read` падает через overlay в базу под кратковременным `read()`-гардом (клонируется только значение, не карта); `storage_write` стейджит в overlay как раньше, cap-check (`MAX_STORAGE_PER_CONTRACT`) читает persisted-сумму под `read()`. Revert-семантика не изменилась — overlay неудачного фрейма отбрасывается.
- **In-place flush/undo** (`core/state/inner.rs`): `flush_storage_writes` и `unapply_call_storage` мержат/восстанавливают через один `write()`-гард на вызов (pre-images → `apply_to` → пересчёт `storage_root` внутри гарда); unapply-create `remove` — через `write()`. Лок нигде не держится через `vm.execute`.
- **`State::clone` — ручной глубокий** (вместо derive): копия карты в **свежий** `Arc` — иначе рабочая копия `apply_block` мутила бы снапшот вызывающего через общий хэндл (ломает инвариант #4). `PartialEq` сравнивает контент через `read()` (у `RwLock` нет `PartialEq`).
- **`StateCache`** (`src/blockchain/state_cache.rs`): `from_state` — `read().clone()` в собственную карту (никогда не делить хэндл с живым `State`); `to_state` — свежий `Arc` над deep-copy (неудачный mid-block apply не должен мутировать закоммиченный снапшот через общий базовый хэндл); `commit` — `Arc::try_unwrap` (typical path O(1), fallback content clone).
- **КГ-тест lazy access** (`core/tests/contract_storage_smt.rs::lazy_storage_setup_is_pointer_stable_across_calls`): 100 последовательных CallTx против контракта с 10 000 persisted keys — `Arc::as_ptr(&ctx.storage)` стабилен между всеми вызовами (один и тот же хэндл, не клон). Per-call flush-cost (пересчёт `storage_root` по всей карте — O(storage)) осознанно вне скоупа: incremental SMT — Stage 3+; в тесте фреймы без записей.
- **ADR-0013 amended**: секция «Amendment: lazy contract storage access (S1.5-FBP06)».
- **Тесты**: новый КГ-тест выше; фикстуры ~15 файлов (core/vm-wasm tests, integration `tests/vm_*`, fuzz targets, examples) переведены на `Default::default()`/`storage_of()`-хелпер; regressions `contract_storage_smt` 9/9, vm-wasm `contract_storage` e2e, `state_cache` persist/load — зелёные.
- **Verification**: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` green.

### Residual (Stage 2+ / FBP07+)

- `receipts_root` в BlockHeader — S1.5-FBP07; regression-каталог обновить — S1.5-FBP08.
- Iterator-based lazy reads против KV-store — Stage 3 (RocksDB); incremental SMT (per-touched-leaf recompute) — Stage 3+; contract storage prune — Stage 3+ через SCIP.

---

## 1.5.3 — vm-wasm/core: nested value-transfer settlement + receipt audit trail (S1.5-FBP05)

**Status**: Done  
**Date**: 2026-10-19  
**Prompts**: S1.5-FBP05 (`analytics/bugfixes-stage1.5.md`)

### Nested value-трансферы коммитятся (withdraw pattern работает)

- **Баг**: `nested_call` двигал value внутри VM (копия accounts фрейма), но `ExecutionResult` не несёт accounts/transfers — `apply_call` коммитил только top-level `CallTx.value`; вложенные трансферы цепочки A→B→C терялись на-chain (`tests/vm_transfer_to_contract.rs` документировал gap как known residual).
- **On-entry crediting** (`vm-wasm/src/lib.rs::run_frame`): top-level entry transfer (`ctx.caller` → `ctx.callee`) селтится **внутри** executor до запуска кода контракта — контракт видит входящий value в балансе и может его переслать (withdraw pattern). Nested-фреймы приходят с уже закрытым трансфером от `nested_call`; конструкторы сохраняют конвенцию FBP04 (endowment кредитуется `apply_create` до старта фрейма).
- **`nested_call`** (`vm-wasm/src/host/calls/mod.rs`): sender = `ctx.storage_address` (не `callee` — для delegatecall-фреймов value тратит баланс делегирующего контракта, mirror Ethereum `address(this)`); guard `kind != Call && value > 0` → `STATUS_FAILED` (defense-in-depth; ABI delegatecall/staticcall value не передают); reentrancy/depth-гейты (S1.5-P13) остаются **до** перевода value. На успех child-фрейма trail пополняется сначала payer→callee, затем трансферами ребенка (порядок для undo).
- **`ExecutionResult.value_transfers` + `Receipt.value_transfers`** (`core/vm/result.rs`, новый `ValueTransfer { from, to, amount }`): commit-order audit trail; `Receipt::from_execution` зеркалит, `from_vm_error` — пусто; `#[serde(default)]` для старого JSON. `serialize_receipt` заканчивается trail (count + per-transfer) — receipts = derived data (не персистятся/не передаются), поэтому **FORMAT_VERSION НЕ бампается**; version-byte receipts-домена зафиксируется вместе с header- commitment (`receipts_root`, FBP07) — осознанное отклонение, зафиксировано в ADR-0013 amendment.
- **`apply_call`/`apply_create`/`unapply`** (`core/state/inner.rs`): новый helper `commit_value_transfers` (per-transfer sequential checked deduct/credit + undo-запись в новое `State.value_transfers_undo` — accumulating, как `storage_undo`, обязателен для chained rollbacks: tip-receipts чистятся при unapply) и `reverse_value_transfers` (reverse commit order). `apply_call`: top-level блок перевода удалён (селтится в VM); EOA fast-path и Success-путь VM коммитят trail через helper. `apply_create`: endowment debit остаётся (up-front credit FBP04), nested-трансферы конструктора коммитятся helper'ом; receipt несёт endowment + nested. `unapply_call`/`unapply_create`: reverse undo-записи, fallback на top-level value из tx (EOA-path/legacy).
- **Latent bug fixed**: transfer-only fast path `apply_call` при `from == to` (self-call) читал оба баланса до записей и **печатал** value; sequential commit/реверс чинит (unit-тест `commit_self_transfer_is_a_no_op`).
- **Отклонения от спеки промпта** (задокументированы, паттерн FBP01/FBP04): audit trail — в `Receipt` (по выбору пользователя) + accumulating undo-map в `State` (нужен для chained rollbacks — одних receipts недостаточно); FORMAT_VERSION не бампается (см. ADR-0013 amendment); top-level transfer селтится в VM (`run_frame`), а не в `nested_call` (nested_call не знает о top-level фрейме) — семантика соответствует задаче промпта.
- **ADR-0013 amended**: секция «Amendment: value settlement & receipt audit trail (S1.5-FBP05)».
- **Тесты**: `tests/vm_transfer_to_contract.rs` переписан (+2 новых: chain A→B→C settles/unapplies с trail+undo, failed chain коммитит ничего; исправлен latent memory-layout баг WAT-фикстуры — `STATUS_KEY` перезаписывала хвост bech32-адреса в data-сегменте); `vm-wasm/tests/contract_storage.rs` +1 (nested value transfer settles + unapply roundtrip); core `inner.rs` unit +4 (commit/reverse, self-transfer no-op, insufficient atomicity, mirror-order chain); core `receipts.rs` +1 (serde default без поля) + sensitivity trail; моки (`SuccessVm`, `WriteVm`, `ScopedVm`) зеркалят top-level settlement из ctx; `SuccessVm` получил `execute_constructor`-override (default делегировал endowment в execute → двойное списание).
- **Verification**: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` green.

### Residual (Stage 2+ / FBP06+)

- Lazy contract storage access (убрать клон `contract_storage` на CallTx) — S1.5-FBP06; `receipts_root` в BlockHeader (+ version-byte lock receipts-домена) — S1.5-FBP07; regression-каталог обновить — S1.5-FBP08.
- Receipts prune / contract storage prune — Stage 3+; constructor fee burning — Stage 5.

---

## 1.5.2 — core/state: constructor execution + CreateTx wire v6 (S1.5-FBP04)

**Status**: Done  
**Date**: 2026-10-19  
**Prompts**: S1.5-FBP04 (`analytics/bugfixes-stage1.5.md`)

### Конструктор Create исполняется при деплое

- **`VmExecutor::execute_constructor` — новая trait-метода** (`core/vm/traits.rs`, default → `execute`): state-слой больше не зависит от того, как рантайм отличает конструктор от вызова. `WasmiExecutor` переопределяет: `run_frame` с `FrameEntry::Constructor` — экспорт `"constructor"` (сигнатуры те же, что у call-диспатча; calldata = `init_args`, staged `(ptr, len)` + `sc::input_read`). Модуль **без** экспорта `"constructor"`: skip-путь резолвится по export-секции модуля **до** инстанцирования — legacy-модули (включая oversized memory, которую лимитер отверг бы при instantiate) продолжают деплоиться без init, `gas_used = 0`.
- **`apply_create` — полный rework** (`core/state/inner.rs`): после `register_code` исполняется конструктор с `gas_limit = CreateTx.gas_limit`. `Success` → flush `storage_overlay` в `State.contract_storage` (пересчёт `storage_root`, инвариант #19 extension) + перенос `endowment` sender → contract + receipt с фактическим `gas_used` и логами. Ошибка (`OutOfGas`/`Failed`) → **failed-receipt семантика** (зеркало `apply_call`; блок применяется): деплой откатывается целиком (нет аккаунта, нет storage, endowment не двигается), nonce потребляется, receipt = `Receipt::from_vm_error(.., create.gas_limit)`.
- **`unapply_create`**: refund endowment **только при Success-receipt** (как `unapply_call`; отсутствие receipt = success), `unapply_call_storage` для записей конструктора, удаление аккаунта, nonce--. Инвариант #4 (round-trip) покрывает constructor-деплой и failed-деплой.
- **`CreateTx`: новые поля `gas_limit: u64` + `constructor_params: Vec<AbiParam>`** (`core/types.rs`, serde defaults; `AbiType`/`AbiParam` + `Hash`). `constructor_params` — зарезервировано под будущий ABI-driven selector (MVP диспатчит по имени); на wire — canonical-имена типов через запятую. `Transaction::create` сохраняет сигнатуру (gas 0, params пусто — legacy); новый `Transaction::create_with(...)`.
- **FORMAT_VERSION 5 → 6** (`core/serialize.rs`): тело Create несёт `constructor_params` + `gas_limit`; общий version-byte двигает и заголовки/receipts — `EXPECTED_GENESIS_HASH` / `EXPECTED_TESTNET_GENESIS_HASH` пересчитаны (`examples/print_genesis_hashes.rs`, procedure BUG-S1-007); golden vectors перегенерированы (`examples/print_serialized_block.rs`, `tests/serialize_golden.rs` 19/19 + новый кейс `create_with` params). Старые data-dir несовместимы (mainnet не запущен — допустимо).
- **Consensus/block-gas**: `verify_transaction` (Create) — `gas_limit ≤ BLOCK_GAS_LIMIT` (0 разрешён — legacy); `enforce_block_gas_limit` резервирует `create.gas_limit` (инвариант #15; helper-default 0 → существующие сценарии не меняются).
- **ADR-0013 amended**: секция «Amendment: constructor convention (S1.5-FBP04)».
- **Тесты**: `vm-wasm/tests/contract_storage.rs` +4 (constructor стейджит `init_args` в storage + endowment/nonce; OutOfGas → rollback без аккаунта/endowment; legacy-без-конструктора → gas 0; unapply round-trip); `tests/vm_deploy_call.rs` +1 component-level (constructor пишет initial supply → call читает); `serialize_golden.rs` +1 (wire v6 с params/gas); `tx_types.rs` +1 (gas_limit > BLOCK_GAS_LIMIT → `InvalidGasLimit`); моки `FailVm` (`contract_storage_smt.rs`, `state_roundtrip.rs`) получили `execute_constructor`-override — deploy succeeds, calls fail.
- **Verification**: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` green.

### Residual (Stage 2+ / FBP05+)

- Nested value-трансферы в `apply_call` — S1.5-FBP05; lazy contract storage — S1.5-FBP06; `receipts_root` в BlockHeader — S1.5-FBP07.
- Constructor fee burning — Stage 5 fee market (сейчас gas = cap, fees = 0); `constructor_params` → ABI-driven selector — Stage 4 SDK.

---

## 1.5.1 — vm-wasm: selector-based dispatch + `sc::input_read` (S1.5-FBP03)

**Status**: Done  
**Date**: 2026-10-19  
**Prompts**: S1.5-FBP03 (`analytics/bugfixes-stage1.5.md`)

### Calling convention: ABI dispatch вместо hardcoded `main()`

- **Selector-based dispatch — `strangecoin-vm-wasm/src/lib.rs`**: `const ENTRY_POINT = "main"` удалён. Calldata ≥ 4 байт при зарегистрированном `ContractAbi` матчится через `entry_by_selector`; hit → вызов WASM-экспорта `entry.name`; miss / нет ABI / < 4 байт → fallback на `main()` (legacy). Попытки вызова по имени: `(i32,i32)->i32`, `(i32,i32)->()`, `()->i32`, `()->()` (порядок в ADR-0013 amended). Экспорт entry отсутствует → `MissingExport` (контракт-баг виден явно); сигнатура не из четырёх → `TypeMismatch`. Nested `call`/`staticcall`/`delegatecall` получают диспатч автоматически (`run_frame` общий).
- **Копирование calldata в linear memory (`stage_calldata`)**: хост выращивает память при необходимости (лимитер → `OutOfMemory`) и кладёт полный `ctx.input` в хвост; копирование unmetered (calldata ограничен размером tx).
- **`sc::input_read(out_ptr, out_len) -> i32` — новая host function** (`host/context/input_read.rs`): bytes written / `-1` буфер слишком мал / `0` пусто; gas 3 (`HostCallWeight::InputRead`, ADR-0014 amended). Позволяет zero-argument экспортам (`main`-стиль) читать calldata.
- **ADR-0013 amended**: секция «Calling convention (S1.5-FBP03)». **ADR-0014 amended**: `HOST_CALL_INPUT_READ = 3`.
- **Тесты**: `basic_execution.rs` +8 (dispatch foo/bar, fallback unknown/short calldata, `MissingExport`, `input_read` через legacy `main` и через `()`-export под селектором, staging в память, grow для 100KB calldata); reentrancy WAT dual-export `main`/`guarded` (`reentrancy_and_limits.rs`, `tests/vm_reentrancy_attack.rs`) — nested-вызов с селектором резолвится строго.
- **Verification**: `cargo test --workspace` green; `cargo clippy --workspace --all-targets -- -D warnings` green.

---

## 1.5.0 — WASM smart contracts (basic)

**Status**: Released (Stage 1.5 complete)  
**Date**: 2026-10-18  
**Prompts**: S1.5-P01..S1.5-P19  
**Gate**: annotated tag `v1.5.0-stage1.5` (Gate Stage 2/3/4)  
**DoD evidence**: `docs/stage1.5/STAGE1_5_SUMMARY.md` (14/14 criteria; #11 — CI pending)

### Агрегат Stage 1.5 proper (P01–P19)

- **ADRs 0012–0015** (renumber from спековых 0011..0014; `fe1afed`): wasmi `=2.0.0` vs RISC-V; JSON ABI для MVP с WIT-миграцией через `format_version`; gas metering (instruction counting + host-call weights); precompiles list.
- **`strangecoin-vm-wasm`** (`7e4a46e`) — wasmi-backed `VmExecutor` (default-on feature `vm-wasm`; light nodes — `--no-default-features`); core остаётся 0 I/O.
- **Account model + tx types** (`84d786c`, `03d47ef`): `Account::{Eoa, Contract}` (code_hash, storage_root, nonce); `Transaction::{Transfer, Create, Call}` с per-variant канонической сериализацией; `MAX_CODE_SIZE`=24KB в `verify_transaction`.
- **Gas** (`e36d401`, `9a5cdfd`): per-tx metering + host-call weights; `BLOCK_GAS_LIMIT`=1M; инвариант **#15 enforced** (pre-execution reservations + post-execution receipts burn).
- **13 host functions** (`e7ac03b`): crypto (secp256k1_verify, bls_verify, blake3, keccak, sha256), storage (read/write), calls (call/delegatecall/staticcall), context (gas_left/block_context), logs (emit_log) — детерминированные, whitelist (V-21).
- **7 precompiles** (`ee85331`): 0x01 ecrecover, 0x02 sha256, 0x03 keccak, 0x04 blake3, 0x05 ed25519_verify, 0x06 bls_aggregate (NotImplemented до Stage 7), 0x07 modexp.
- **JSON ABI** (`66c5659`, gap-closure S1.5-P12): `AbiDocument`/`AbiType`, head/tail encode/decode (32-byte words, 4-byte BE offsets/lengths, canonical-offset enforcement), blake3-4B `method_selector` (golden vectors), `"wit-v2"` → NotImplemented.
- **Reentrancy + limits** (`0be19c8`): `non_reentrant` ABI-флаг + call_stack → `ReentrancyDetected`; caps: code 24KB, storage 1MB/contract, depth 1024, memory 1MB (16 pages), stack 1M.
- **Events/receipts** (`9007e91`): `Log`/`Receipt`/`TxStatus` на каждый tx; receipts sub-trie; инвариант **#18 enforced**.
- **Contract storage в SMT** (`9a5cdfd`): per-contract sub-trie, `storage_root` в account leaf → глобальный `state_root` (инвариант **#19 extension**); unapply/reorg round-trip; true Verkle — Stage 3+ (ADR-0006 amended).
- **Fuzzing** (`3f9c8b5`): 4 cargo-fuzz targets (host_functions, gas_metering, storage_trie, differential wasmi vs wasmtime) + CI jobs.
- **Интеграционные тесты** (`6136ce4`): vm_{deploy_call, transfer_to_contract, reentrancy_attack, gas_exhaustion, precompiles_integration} end-to-end на regtest.
- **Регрессия инвариантов** (`274b6b9`): `docs/stage1.5/INVARIANTS_ENFORCED.md` — 21 enforced + #20 deferred Stage 5; threat model v3.1 (V-18..V-21 Mitigated), `docs/stage1.5/THREAT_MODEL_STAGE1_5.md`.

### Verification (2026-10-18)

- `cargo test --workspace` — green (core lib 96 + abi_roundtrip 14 + vm-wasm 139 + node integration matrix).
- `cargo clippy --workspace --all-targets -- -D warnings` — green.
- Differential wasmi vs wasmtime (`vm-wasm/tests/differential.rs`, 13) — green; coverage-guided cargo-fuzz — CI, локально не верифицировано (Windows).

### Residual (Stage 2+ / mainnet freeze)

- Block-STM — Stage 3+; EIP-1559 / AA — Stage 5; WIT ABI — Stage 4+; BLS12-381 + `bls_aggregate` — Stage 7; K-framework / ZK-VM — Stage 6+.
- Ops-gates: BUG-S1-013 (PGP-key), BUG-S1-015 (offline genesis key) — mainnet freeze.
- Прочее: `docs/stage1.5/STAGE1_5_SUMMARY.md` §4 (constructor exec, nested value transfers, receipts fold, Verkle, TLA+ VM).

---

## 1.1.8 — Stage 1.5 proper: contract storage в SMT + block gas limit, инварианты #15/#19 (S1.5-P15)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P15

### Contract storage в общем state trie + gas-limit enforcement

- **`ContractStorage` / `ContractStorageMap` / `ContractStorageOverlay` — `core/state/contract_storage.rs` (новый)** — пер-контрактные map (32-byte slot → value); overlay — write-set кадра с `from_writes` / `preimages_of` (пре-образы для undo) / `apply_to` / `root_from` (пост-flush sub-root без мутации base). `ContractStorageMap` = address → slot map, re-export из `strangecoin_core`.
- **`contract_storage_root(entries) — core/state/sparse_merkle.rs`** — sub-trie depth-256: key = slot key, leaf = `blake3(0x03 ‖ key ‖ value)` (доменный тег — три leaf-пространства account/receipt/storage не коллидируют); пустое хранилище → `[0;32]` (sentinel с P07, deploy-дефолт не меняется).
- **`ExecutionContext` — scoped storage (новые поля)** — `storage: ContractStorageMap` (снапшот persisted-хранилища всего цепочки; сидируется `apply_call` из `State.contract_storage` — nested call видит свои и чужие persisted-ключи), `storage_overlay: ContractStorageMap` (записи per contract), `storage_address: String` (какой контракт читает/пишет кадр; delegatecall сохраняет адрес родителя — callee-код на storage вызывающего). `storage_read` = overlay → base fall-through; `storage_write` — cap считает persisted + staged ≤ 1 MB (threat V-20, теперь против полного контракта, не только overlay).
- **`ExecutionResult.storage_overlay: ContractStorageMap`** — записи всех скоупов кадра возвращаются в core; precompile/transfer-пути — пустая map.
- **`State { balances, contract_storage, receipts, storage_undo }` — `core/state/inner.rs`** — `PartialEq` сравнивает balances **и** contract_storage (round-trip инварианта #4); `storage_undo: txid → Vec<(contract, key, Option<value>)>` — derived data tip-блока для reorg. `apply_call`: сидирует `ctx.storage` → `vm.execute` → при `Success` `flush_storage_writes` флашит каждый contract-скоуп (`ContractStorageOverlay::from_writes` → `apply_to`, пересчёт `storage_root` в account record — **инвариант #19 extension**), пре-образы → undo; failed frame отбрасывает записи. `unapply_call_storage` (новый): restore пре-образов + пересчёт storage_root (пустое → sentinel). `unapply_create` удаляет storage-запись. Undo накапливается через apply (chained unapply нескольких tip-блоков); `StateCache::commit` сбрасывает его каждый блок — в продакшене не растёт.
- **`root_after_with_vm(state, block, chain_id, allow_zero, vm)` — `core/state/mod.rs`** — mirror `root_after` через `apply_block_with_vm`: Create/Call блоки теперь валидируемы на уровне core (инвариант #19 покрывает contract storage); `root_after` (NoVm) — transfer-only, без изменений.
- **`enforce_receipt_gas_limit` — `src/blockchain/block_executor.rs`** — пост-execution **инвариант #15**: `sum(receipt.gas_used) ≤ BLOCK_GAS_LIMIT` после `apply_and_execute` (implies reservation-проверкой P09, но ловит ошибку metering'а); `BlockGasLimitExceeded`.
- **`StateCache` (узел)** — поле `contract_storage` прокидывается в `from_state`/`to_state`/`commit`/`replace` + `set_contract_storage`/`contract_storage()`; персист в LevelDB ключ `b"contract_storage"` (JSON-DTO `ContractStorageJson`: hex-ключи, sorted — детерминированные байты; отсутствующий ключ старых БД → пустая карта); `debug_db` + skip-list итератора учтывают новый ключ. Wire-формат (`BlockchainDeserialize`) не менялся — adopt/rebuild реконструирует storage replay'ем через VM.
- **Nested-call скоупы** — `nested_call`: Call/Static → `storage_address = to`; DelegateCall → storage-адрес родителя; child наследует оба map, при успехе parent = child (scoped-карты — записи callee-контракта летят в его скоуп, не в родительский). Cross-contract persisted-чтения работают (весь storage в ctx).
- **Тесты** — `core/tests/contract_storage_smt.rs` (8, новый): flush + storage_root/state-root (#19) + `root_after_with_vm` accept/reject, seeded-base persistence между блоками, unapply restore (chained, точный state root), failed call discard, EOA-скоуп игнорируется, детерминизм replay, PartialEq покрывает storage. `vm-wasm/tests/contract_storage.rs` (6, новый, wasmi e2e): write-flush + invariant #19, второй call читает persisted base, unapply roundtrip, **nested call A→B пишет в scope B** (внешний контракт не тронут), write > 1 MB cap → Failed без flush, детерминизм replay. `block_executor` unit (+2): receipt-gas limit boundary. `sparse_merkle` unit (+2): storage root sentinel/детерминизм/чувствительность; `contract_storage.rs` unit (+5). `cargo test --workspace` green, `clippy -D warnings` green.

### Not in this change

- Nested value-трансферы не коммитятся в `apply_call` (MVP P14, residual — S1.5-P17+).
- Конструктор Create не исполняется (MVP P14) — S1.5-P17.
- Клон всего `contract_storage` на каждый CallTx — O(размер хранилища); mainnet-путь — lazy state access через host functions (Stage 3+).
- Fold `receipts_root` в глобальный `state_root` — отдельное решение (receipts хранятся как данные sub-trie, в account-леафы не fold'ятся).

---

## 1.1.7 — Stage 1.5 proper: events/logs — Log + Receipt, инвариант #18 (S1.5-P14)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P14

### Receipts end-to-end: types, VM execution in `apply_block`, sub-trie

- **`TxStatus` 4 варианта — `core/vm/result.rs`** — `Success | Reverted | OutOfGas | Failed` (+ `canonical_byte()` для канонического encoding); `calls/mod.rs` маппит `OutOfGas | Failed → STATUS_FAILED`.
- **`Receipt` по спеке** — `{ txid, gas_used, logs, status, block_height, tx_index }` + `Receipt::from_execution(txid, h, i, &ExecutionResult)` и `Receipt::from_vm_error(...)` (исключительный отказ сжигает полный `gas_limit`, логов нет). Каноническое кодирование — `serialize::serialize_receipt`; порядоко-независимый commitment — `serialize::compute_receipts_root` (sorted blake3 leaves + `merkle_root`; пустой список → `[0;32]`).
- **`VmExecutor::register_code(address, wasm) -> Result<(), VmError>`** — валидация модуля при регистрации (`Module::new`); `WasmiExecutor` имплементирует (insert + validate), `MockVmExecutor` — no-op.
- **`State { balances, receipts }` + `apply_block_with_vm<V: VmExecutor>` — `core/state/inner.rs`**:
  - `Create` — deploy: `derive_contract_address(from, nonce_pre, chain_id)`, endowment `sender → contract`, install `Account::Contract { code_hash: blake3(init_code), storage_root: [0;32], nonce: 1 }`, `vm.register_code`, receipt `Success gas 0` (конструктор не исполняется — MVP).
  - `Call` — nonce++ всегда; callee-EOA → value-transfer + receipt `Success gas 0`; контракт → `ExecutionContext` (overlay ∅, input = `tx.data`) → `vm.execute`; value переводится **только при Success**; `Ok` → `from_execution`, `Err` → `from_vm_error` (OutOfBounds → `OutOfGas`).
  - `apply_block` (без VM) — transfer-only путь, Create/Call → `UnsupportedTxType` (light-node / feature-off).
  - `receipts` — производные данные tip-блока: ручной `PartialEq` сравнивает **только balances** (apply/unapply round-trip инварианта #4 сохраняется); `unapply_block(state, block, chain_id)` (**новый аргумент**) реверсирует Create (remove account + refund endowment) / Call (value — только если receipt Success; без receipts — по умолчанию reverse), затем `receipts.clear()`.
- **Receipts sub-trie — `core/state/sparse_merkle.rs`** — key = `txid`, leaf = `blake3(0x02 ‖ serialize_receipt)`; `receipts_subroot`, `prove_receipt`, `verify_receipt_proof` (reuse `hash_range`/`collect_siblings`). Корень хранится как данные (верифицируемый proof'ом); fold в глобальный `state_root` — S1.5-P15 (один rebuild генезиса вместо двух).
- **Узел** — `Blockchain.codes` (address → WASM, ре-выводится из Create-tx цепочки: `codes_from_chain`/`collect_block_codes` — invariant #1 стиль; восстанавливается при open/rebuild/adopt) и `Blockchain.receipts` (tip receipts; `BlockchainFacade::tip_receipts()`). `validate_and_apply` через feature-gated `apply_and_execute`: с `vm-wasm` — wasmi-executor из `view.codes` + `apply_block_with_vm`; без фичи — `apply_block`. `commit_block` коммитит receipts + коды; `rebuild_from_chain` возвращает `(StateCache, Vec<Receipt>)` и накапливает codes по ходу replay; `try_adopt_candidate` ре-устанавливает codes + receipts; cumulative gas_used ≤ 1M остаётся покрыт reservation-проверкой P09 (фактический gas — в receipts).
- **Иммутабельность (#18)** — нет API мутации receipts; замена только целиком при commit/adopt/rebuild; rebuild из цепочки выигрывает при расхождении.
- **Тесты** — `core/tests/receipts.rs` (12): from_execution/from_vm_error, canonical determinism/sensitivity, serde roundtrip, compute_receipts_root (empty/deterministic/order-independent), subroot prove/verify + tamper/wrong-proof. `core/tests/state_roundtrip.rs` (+2): Create+Call apply/unapply через mock (Success и OutOfGas), balances round-trip. `core/src/state/inner.rs` unit (+3): transfer receipts, unapply clear, PartialEq игнорирует receipts, без VM Create/Call отклоняются. `vm-wasm/tests/events_and_receipts.rs` (11): emit_log → Receipt log (address/topics/data), max_topics 4 → abort без логов, OutOfGas receipt сжигает budget, trap-after-log дискардит логи, детерминизм, **e2e `apply_block_with_vm`**: Create+Call(emit_log) в одном блоке → log-receipt + value-transfer + subroot proof; failed-call (infinite loop) → `OutOfGas`, value не двигается; unapply reverses; register_code отклоняет невалидный wasm. `tests/receipts.rs` (4, node): genesis/mined-transfer receipts в `tip_receipts`, rebuild ре-выводит идентично, receipts заменяются, не копятся. `cargo test --workspace` green, `clippy -D warnings` green.

### Not in this change

- Персист contract storage (`storage_root` updates, `unapply_call` для storage) — S1.5-P15.
- Fold `receipts_root` + `storage_root` в глобальный `state_root` / `root_after` extension / rebuild генезиса — S1.5-P15.
- Исполнение конструктора при Create — S1.5-P15/P17.
- Selector-based ABI dispatch (`ENTRY_POINT = "main"`) — S1.5-P17.
- Биллинг gas (списание у плательщика): gas = cap, fees как сейчас — Stage 5 fee market.

---

## 1.1.6 — Stage 1.5 proper: reentrancy guard + limits (S1.5-P13)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P13

### Reentrancy guard (threat V-18) + execution limits (V-19/V-20, ARCHITECT3 §3.9)

- **Minimal ABI stub — `crates/strangecoin-core/src/abi/mod.rs`** — `AbiEntry { name, selector, non_reentrant }` + `ContractAbi { format_version: "json-v1", entries }`; full JSON ABI encode/decode dispatch stays S1.5-P12. Registered via **`WasmiExecutor::insert_abi(address, abi)`**, shared into frames through `HostState.abis` (like `code`).
- **Reentrancy guard** — `nested_call` computes `is_reentrant = call_stack.contains(to)` (self-call and call-back-to-outer-frame both covered) and sets `ExecutionContext.reentrant` on the child; if the target's ABI entry matching the first 4 calldata bytes carries `non_reentrant`, the host function aborts with **`VmError::ReentrancyDetected`**. Reentrancy without the flag stays legal (test: storage-guarded self-call runs to completion). Security errors **bubble through parents** instead of degrading to a generic failed child (a mid-stack violation fails the whole transaction deterministically).
- **Typed host-error channel** — `VmHostError(VmError)` (wasmi `HostError`, `error.rs`): `call`/`storage_write` failures survive the engine round-trip via downcast in `From<wasmi::Error> for WasmiError` — exact variant, no string parsing. `From<WasmiError> for VmError` now passes `Core(inner)` through unwrapped.
- **`max_code_size` 24 KB** — `consensus::verify_transaction` Create branch rejects `init_code.len() > MAX_CODE_SIZE` with `InvalidContractDeploy` (boundary: exactly 24 KB accepted, 24 KB + 1 rejected, both signed-tx verified).
- **`max_storage_per_contract` 1 MB** — `storage_write` sums staged value bytes (replacing the same key is free of double-count) and aborts with **`VmError::MaxStoragePerContract`** when the next write crosses the cap (10 × 100 KB accepted, 11th rejected).
- **`max_call_depth` 1024** — enforced at the top of `nested_call` for **all three variants** (`call`/`delegatecall`/`staticcall` share it): `depth + 1 > 1024` → **`VmError::MaxCallDepth`** before the target is touched (boundary tests at 1023/1024).
- **`max_stack_size` + wasm recursion (wasmi config)** — `run_frame` sets `Config::set_max_stack_height(1_000_000)` and `set_max_recursion_depth(MAX_CALL_DEPTH)`; both exhaustion paths trap `StackOverflow` → **`VmError::OutOfMemory`** (runaway `(func $f (call $f))` recursion traps long before fuel runs out — asserted `OutOfMemory`, not `OutOfGas`).
- **`max_memory_size` 1 MB (wasmi store limiter)** — `HostState.limits = StoreLimitsBuilder::memory_size(16 × 64 KiB).trap_on_grow_failure(true)` installed via `Store::limiter`: a module declaring 17 pages fails instantiation, and `memory.grow` past 16 pages traps `GrowthOperationLimited` → **`VmError::OutOfMemory`**.
- **Core constants — `crates/strangecoin-core/src/vm/limits.rs`** (runtime-free, like `BLOCK_GAS_LIMIT`, so consensus checks need no `vm-wasm`): `MAX_CODE_SIZE`, `MAX_STORAGE_PER_CONTRACT`, `MAX_CALL_DEPTH`, `MAX_MEMORY_PAGES`/`MAX_MEMORY_BYTES`, `MAX_STACK_HEIGHT`, re-exported from `strangecoin_core::vm`.
- **Tests** — `vm-wasm/tests/reentrancy_and_limits.rs` (13): self-call rejected/allowed×2/no-ABI, cross-contract A→B→A bubbling, depth 1023 allowed / 1024 rejected, CreateTx 24 KB boundary ×2, storage 1 MB boundary ×2, memory declaration + `memory.grow`, runaway recursion. `cargo test --workspace` green (P10's 43 host-function tests unaffected), `clippy -D warnings` green.

### Not in this change

- Real ABI dispatch (selector → entry point, `input` accessors) — S1.5-P12.
- Receipts/logs persistence, SMT overlay flush — S1.5-P14/P15.
- Consensus-gas freeze for limits — SCIP-gated after mainnet freeze (ADR-0014 policy).

---

## 1.1.5 — Stage 1.5 proper: host functions — crypto + storage + calls + context + logs (S1.5-P10)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P10

### Host functions — the full S1.5-P10 set (12 new + `gas_left` from P09 = 13)

- **`crates/strangecoin-vm-wasm/src/host/`** — one module per host function, all registered under the `sc` namespace via `host::register(Linker)`, every one charges its ADR-0014 `HostCallWeight` **before** doing work and validates its memory-pointer inputs (threat V-21: a malicious module must never panic the host or read/write out of bounds):
  - **`crypto/`** — `secp256k1_verify(pk33, hash32, sig64)` → `1/0` (malformed material = `0`, bad memory = frame abort; gas 3000), `bls_verify` (**NotImplemented until Stage 7** — charges 12000 then fails the frame, no BLS12-381 dep), `blake3`/`keccak`/`sha256` via shared `hash_host` (`(in_ptr, in_len, out_ptr)` → `1`, or `0` when the out-buffer can't fit the digest so the contract can retry; ADR-0014 length-based formulas).
  - **`storage/`** — `storage_read(key_ptr, out_ptr, out_len)` → bytes written / `0` absent / `-1` buffer too small (gas 200); `storage_write(key_ptr, val_ptr, val_len)` → `1` (gas 5000, **refused in read-only frames**). Per-contract size cap lands in S1.5-P13; overlay wiring to the SMT in S1.5-P15.
  - **`calls/`** — `call`/`delegatecall`/`staticcall` share `nested_call`: child `ExecutionContext` derived with `depth + 1`, `read_only` propagated (staticcall forces it), value transfer for `call` only (insufficient balance → `STATUS_FAILED` + full child-budget burn), precompile fast-path reuses ADR-0015 `dispatch_precompile` (B's `call("0x02", …)` runs sha256), merge-on-success of child storage overlay/accounts/logs (revert keeps parent state untouched), gas = 700 base + child consumption deducted from the parent's single fuel counter, return data truncated into the caller's out-buffer (full copy in `last_return_data`). ABI status codes `0/1/2` (OK/reverted/failed); target length capped at 128 bytes (V-21).
  - **`context/`** — `block_context(out_ptr, out_len)` → `height ‖ timestamp ‖ gas_limit ‖ coinbase` LE (`-1` if the buffer is too small, gas 3 — consensus timestamp, never wall clock); `gas_left()` (P09) unchanged.
  - **`logs/`** — `emit_log(topics_ptr, topics_count, data_ptr, data_len)` → `1`; ≤ 4 × 32-byte topics (Ethereum-style), gas `375 + 375/topic`, **refused in read-only frames**; logs ride `ExecutionResult.logs` (receipts in S1.5-P14).
- **Memory-pointer ABI** — `host/abi.rs`: `read_bytes`/`read_array32`/`write_bytes` bounds-check every access against the current linear-memory size; a bad pointer aborts the frame with a host error (not an engine panic).
- **`ExecutionContext` gains `read_only: bool`** (core `vm/context.rs`) — set by `staticcall` for the child frame; `storage_write`/`emit_log` gate on it.
- **`run_frame` + `FrameOutcome`** (`vm-wasm/src/lib.rs`) — one call frame runs in a fresh engine/store and returns the result *plus* mutated working state (storage overlay, accounts, logs, return data) so nested calls merge child → parent on success; `WasmiExecutor.code` is an `Rc<HashMap>` shared into nested frames (zero copies per nested call).
- **Tests** — `vm-wasm/tests/host_functions.rs` (42): every host function gets valid + invalid + gas coverage through real wasmi execution of WAT fixtures — blake3/keccak/sha256 known vectors (`"abc"`) + out-of-bounds out-buffer → `0` + out-of-bounds in-buffer → frame abort + OOG below weight + gas-formula deltas via `gas_left`; secp256k1 valid/tampered/garbage-key/OOG; bls NotImplemented ×3 (message, below-weight OOG, determinism); storage write→read roundtrip, absent key → `0`, small buffer → `-1`, read-only refusal, OOG; block_context height/`-1`/gas; emit_log topic+data, >4 topics abort, OOG; nested call return-data copy, EOA call, precompile reuse, insufficient balance, 3-frame depth chain propagating the grandchild's return, gas base+child and determinism; delegatecall shared overlay / EOA / gas; staticcall write-blocked / return-data / gas; too-long target rejected. Unit tests for `transfer_value` in `host/calls/mod.rs` (3). `cargo test --workspace` green, `clippy -D warnings` green.

### Not in this change

- Reentrancy guard, `max_call_depth`, `max_code_size`, per-contract storage cap, wasmi stack/memory limits — S1.5-P13 (minimal ABI stub for the `non_reentrant` flag ships there).
- JSON ABI dispatch (real entry-point selection instead of `main`) — S1.5-P12.
- Sparse Merkle overlay flush + receipts/logs into `apply_block` — S1.5-P14/P15.
- Normative gas-cost freeze — SCIP-gated after mainnet freeze (ADR-0014/0015 policy).

---

## 1.1.4 — Stage 1.5 proper: precompiles 0x01..0x07 (S1.5-P11)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P11

### Precompiles (ADR-0015) — 7 built-in contracts at reserved addresses

- **`crates/strangecoin-vm-wasm/src/precompiles/`** — dispatcher `dispatch_precompile(callee, data) -> Result<PrecompileOutput, PrecompileError>` + one module per precompile: `0x01 ecrecover` (secp256k1 recovery, 97-byte `hash‖v‖r‖s` input, 33-byte compressed pubkey or empty on recovery failure, gas 3000), `0x02 sha256` (50+12/word32), `0x03 keccak` (Keccak-256 Ethereum padding 0x01 via `tiny-keccak`, 30+6/word32), `0x04 blake3` (50+6/chunk64, same primitive as chain serialization), `0x05 ed25519_verify` (`pubkey32‖sig64‖msg`, output 32-byte 1/0, gas 2000, RFC 8032 vectors), `0x06 bls_aggregate` (**NotImplemented until Stage 7**, reverts after charging 12000), `0x07 modexp` (Ethereum-style `base_len‖exp_len‖mod_len` 3×32-BE headers, square-and-multiply over u64 limbs — no bigint dep, gas 50+50/result-byte).
- **`WasmiExecutor::execute`** routes reserved callees to `execute_precompile` before WASM instantiation (no code lookup; precompile wins even if code were registered under `0x0N`). `ExecutionContext` gains **`input: Vec<u8>`** (calldata: `CallTx.data` top-level, nested-call `data` later) — the field WASM/ABI will read in S1.5-P12.
- **Failure semantics (ADR-0015)** — success: declared gas; `InvalidInput` (bad length/encoding/size overflow): revert + **full call-frame gas burn**; `NotImplemented`: revert + declared gas (12000). Declared gas > `gas_limit` → `OutOfGas`. Precompiles never panic; length headers validated (checked adds) before allocation (threat V-21).
- **Core** — `VmError::NotImplemented { feature }` (additive; used by `0x06` and future Stage 7 stubs). `strangecoin_core::address::is_precompile_address` (`0x01..0x07`, from S1.5-P08) is the single reserved-range gate.
- **New deps (vm-wasm)** — `secp256k1 0.29 +recovery` (same pin as core), `sha2 0.10`, `blake3 1`, `tiny-keccak 2 (keccak)`, `ed25519-dalek 2`.
- **Tests** — `vm-wasm/tests/precompiles.rs` (36): per-precompile valid/invalid/gas (ecrecover recover/tamper/bad-v/short, sha256+keccak+blake3 known vectors + gas word/chunk schedules + keccak≠NIST-SHA3, ed25519 RFC 8032 vector/tamper/short/bad-pubkey, bls NotImplemented×3, modexp 2^10 mod 1000 / 3^5 mod 13 / zero-exp / zero-mod / mod-one / padding / truncated header+body / huge length), dispatcher routing + unknown address + reserved-range cross-check with core, executor integration (sha256 CallTx-style without WASM, bls revert+12000, invalid-input full burn, OOG below declared, NoCode for non-precompile, precompile wins over registry). Drive-by: `gas_metering.rs` clippy `manual_range_contains`. `cargo test --workspace` green, `clippy -D warnings` green.

### Not in this change

- In-contract `call("0x0N", data)` host path — S1.5-P10 `call`/`staticcall`/`delegatecall` host functions will reuse `dispatch_precompile`.
- Remaining 12 host functions (crypto/storage/calls/context/logs) — S1.5-P10 (incomplete: only `gas_left` shipped with P09).
- `state::apply_block` Create/Call execution + receipt gas — S1.5-P15.
- Normative gas-cost freeze — SCIP-gated after mainnet freeze (ADR-0014/0015 policy).

---

## 1.1.3 — Stage 1.5 proper: gas metering + block gas limit (S1.5-P09)

**Status**: In progress  
**Date**: 2026-10-16  
**Prompts**: S1.5-P09

### Gas metering (ADR-0014) + invariant #15 first enforced

- **Instruction counting** — wasmi `=2.0.0` engine runs with `Config::consume_fuel(true)`; fuel is deducted continuously per operator (1 per substantive op, 0 for Nop/Drop/control markers — wasmi 2.0 default `OperatorCost`), `gas_used = gas_limit - store_fuel`. **Wasmi 2.0 removed the `ConsumptionStrategy::RecurringBlock` API** referenced by the pre-pin pseudocode/ADR sketch — strategy note updated in `vm-wasm/src/lib.rs` doc; semantics unchanged (continuous accounting, `BASE_INSTRUCTION_GAS = 1`).
- **Host-call weights** — `crates/strangecoin-vm-wasm/src/gas.rs`: `HostCallWeight` enum covers all 14 S1.5-P10 host functions + `MemoryGrow`, `gas()` applies ADR-0014/0015 formulas (`Secp256k1Verify=3000`, `BlsVerify=12000`, `Blake3=50+6/chunk64`, `Keccak=30+6/word32`, `Sha256=50+12/word32`, `StorageRead=200`, `StorageWrite=5000`, `Call/DelegateCall/StaticCall=700` sketch, `BlockContext=3`, `GasLeft=3`, `EmitLog=375+375/topic`, `MemoryGrow=3`); constants are SCIP-gated after mainnet freeze.
- **`FuelGasCounter`** — implements core `GasCounter` (`spend`/`gas_left`/`gas_used`) + inherent `spend_host_call(HostCallWeight)`; pure-logic counter, unit-tested without a runtime. **`charge_host_call(caller, weight)`** — in-engine counterpart deducting from the wasmi store's single fuel counter before host work (insufficient fuel → `TrapCode::OutOfFuel` → `VmError::OutOfGas`).
- **First host function: `sc::gas_left()`** — `crates/strangecoin-vm-wasm/src/host/` (namespace `sc`, charge 3 then return remaining fuel); registration path (`host::register` into `Linker`) established for S1.5-P10's remaining 12 functions.
- **`BLOCK_GAS_LIMIT = 1_000_000`** — consensus constant in **core** (`strangecoin_core::vm::gas`, runtime-free) so block validation enforces it without the `vm-wasm` feature.
- **Invariant #15 (first enforced)** — `block_executor::enforce_block_gas_limit`: `sum(CallTx.gas_limit) <= BLOCK_GAS_LIMIT` in `validate_and_apply` (full `gas_limit` is reserved up-front per ADR-0014; `Transfer`/`Create` reserve 0); new error `StrangecoinError::BlockGasLimitExceeded { total, limit }`.
- **Tests** — `vm-wasm/tests/gas_metering.rs` (9): infinite loop → `OutOfGas` (<50 ms CI-safe; local sub-ms), 10M-iteration compute under 1M gas → `OutOfGas`, `gas_left()` returns remaining budget + decreases across probes, host-call determinism, insufficient fuel for host call → `OutOfGas`, `FuelGasCounter` spend/underflow, ADR-0014 weight table; `block_executor` unit-тесты (5): empty/transfer-only/at-limit accepted, over-limit (multi-tx + single-tx) rejected. `cargo test --workspace` green, `clippy -D warnings` green.

### Not in this change

- Remaining 12 host functions (crypto/storage/calls/context/logs) — S1.5-P10 (consumes `HostCallWeight` + `charge_host_call`).
- `gas_left()` as an in-contract import is available now; full host ABI (memory pointer convention) lands with the P10 set.
- Receipt gas accounting in `state::apply_block` (Create/Call still `UnsupportedTxType`) and miner-side block assembly limit — S1.5-P15; until then the invariant guards validation/adoption only.
- Gas price / fee market — Stage 5.

---

## 1.1.2 — Stage 1.5 proper: Tx types transfer/create/call (S1.5-P08)

**Status**: In progress  
**Date**: 2026-10-15  
**Prompts**: S1.5-P08

### Transaction enum + canonical FORMAT_VERSION 5

- **Breaking (consensus):** `Transaction` — плоская структура → enum `Transfer(TransferTx) / Create(CreateTx) / Call(CallTx)`; канонический encoding **FORMAT_VERSION 4 → 5**: `version | tag(0=transfer,1=create,2=call) | variant payload`; **`fee` входит в подписываемые байты каждого варианта**. Десериализатор принимает только v5 (чистый break — mainnet не запущен, regtest/devnet цепочки одноразовые).
- **Regenerated (S1.5-P08):** `EXPECTED_GENESIS_HASH` → `0xfcd79a70…653101`, `EXPECTED_TESTNET_GENESIS_HASH` → `0x23dde7b1…b8cf89` (пересчёт через `examples/print_genesis_hashes.rs`); `genesis.json`/`genesis-testnet.json` поля `genesis_hash` обновлены; golden vectors `tests/serialize_golden.rs` перегенерированы (18 тестов, procedure BUG-S1-007).
- `TransferTx { from, to, amount, fee, nonce, chain_id, signature, is_coinbase }`; `CreateTx { from, init_code, init_args, endowment, fee, nonce, chain_id, signature }`; `CallTx { from, to, data, value, gas_limit, fee, nonce, chain_id, signature }`; accessors (`sender()/receiver()/value()/nonce()/chain_id()/fee()/is_coinbase()/signature_mut()`) + конструкторы `transfer/coinbase/create/call`.
- `verify_transaction` per-variant: подпись ECDSA-recoverable поверх канонических байтов варианта (payload в подписи — replay protection инварианта #10); shape-проверки: `Create` → пустой `init_code` = `InvalidContractDeploy`, `Call` → `gas_limit == 0` = `InvalidGasLimit`; coinbase-bypass только у `Transfer.is_coinbase`.
- `mempool::insert` валидирует все 3 варианта: nonce (core `validate_nonce`), баланс `value()+fee()` против состояния и пула, chain_id; RBF-логика без изменений.
- `state::apply_block`/`unapply_block`: **Transfer** — прежняя логика (deduct/credit/nonce); **Create/Call → `CoreError::UnsupportedTxType`** до S1.5-P15 (исполнение/contract storage — отдельный промпт).
- Serde-совместимость: `Transfer` сериализуется в legacy flat JSON `{sender, receiver, …}` (+ `fee`, default 0); `Create`/`Call` — internally tagged `{"type":"create"|"call",…}`; старые LevelDB-блобы и `GET_BLOCKCHAIN` снапшоты десериализуются как Transfer.
- `address::derive_contract_address(creator, nonce, network_id)` — bech32m-адрес контракта из `blake3("sc-contract-addr"‖creator‖nonce)` (32-byte payload не коллидирует с 33-byte EOA); `address::is_precompile_address` — guard диапазона `0x01..0x07` (ADR-0015, полный dispatch — S1.5-P11).
- Тесты: новый `crates/strangecoin-core/tests/tx_types.rs` (20 тестов: round-trip 3 вариантов, sign/verify, tamper-rejection, shape, serde-совместимость, apply-gate); mempool unit-тесты (8: transfer/create/call accepted, replay/cross-chain/gas_limit/init_code rejected, endowment balance accounting); `derive_contract_address` тесты (address.rs). Regression: Stage 0/1 тесты обновлены под конструкторы, `cargo test --workspace` зелёный.

### Not in this change

- Contract deploy/call **state transition** (установка ContractAccount, endowment transfer, execute) — S1.5-P15 (`state::apply_call`); код байтов не персистится до P15.
- Fee market / минимальная комиссия — Stage 5 (fee сейчас подписывается, но не валидируется на минимум; RBF использует прежний feerate-прокси).
- ABI-кодирование payload (`data`/`init_args` — «сырые» байты) — S1.5-P12.

---

## 1.1.1 — Stage 1.5 debt track (BUG-S0-011 + S1.5-P04 + S1.5-P01)

**Status**: In progress  
**Date**: 2026-10-08  
**Prompts**: S1.5-P02 (BUG-S0-011/014/016), S1.5-P04 (BUG-S0-018/019), S1.5-P01 (BUG-S0-015), BUG-S0-020, BUG-S1-001, BUG-S1-002, BUG-S1-003, BUG-S1-005, BUG-S1-006, BUG-S1-015 (tooling)

### BUG-S0-011: Sparse Merkle Tree replaces flat «Verkle»

- **Breaking:** `state_root` computation changed. Historical roots from the flat 256-slot structure are invalid. Reset LevelDB or resync testnet nodes. Wire `FORMAT_VERSION` unchanged (4).
- `crates/strangecoin-core/src/state/verkle.rs` **removed** → `sparse_merkle.rs`
- `SparseMerkleTrie`: binary tree, depth 256 over `blake3(address)` (256-bit key, MSB-first); leaf = `blake3(key‖balance‖nonce)`; internal = `blake3(left‖right)`; empty subtree hashes precomputed
- Closes **BUG-S0-011** (not a Verkle — now honestly an SMT), **BUG-S0-014** (no collisions for n ≤ 2^256; sweep 256→512 test), **BUG-S0-016** (`prove(address, account)` validates the claimed account against the trie; mismatch → `CoreError::ProofAccountMismatch`; pruned `(0,0)` proven by empty slot)
- Proof: 256 sibling hashes (8 KiB), one per level; `verify_proof` walks leaf→root
- **Breaking API (BUG-S0-016):** `SparseMerkleTrie::prove` → `Result<Vec<[u8; 32]>, CoreError>`; `build_witness` → `Result<StateWitness, CoreError>`
- ADR-0006 amended: honest SMT decision; true Verkle/KZG deferred to Stage 3+
- API surface unchanged for callers: `compute_state_root`, `root_after`, `build_witness`, `verify_block_stateless`
- Tests: unit + proptest (1000+ accounts unique root; 256→512 sweep; prove/verify round-trip; tamper rejection); full workspace green

### S1.5-P04: blockchain facade decomposition (BUG-S0-018/019)

- `src/blockchain/blockchain_facade.rs`: **1578 → 361 lines** (КГ ≤400 met; residual-trim: serde/wire moved out)
- Moved out of facade:
  - `block_executor.rs`: mining (`mine_block`, `mine_block_inner`), `commit_block`, genesis/grant construction
  - `state_cache.rs`: `open_blockchain` (DB open/load/migrate), LevelDB save, `add_transaction`, `validate_chain`, address migrations
  - `chain_selector.rs`: **real component** (BUG-S0-019) — `try_adopt_candidate`, `chain_has_tx`, `headers_from_height`, `blocks_by_hashes` + unit tests; **wire snapshot + serde** (`BlockchainDeserialize`, `Serialize`/`Deserialize` для `Blockchain`) — residual-trim 2026-10-08; pure fork-choice algorithm stays in core (strangler)
- Line-count evidence (`wc -l src/blockchain/*.rs`): facade 361, block_executor 571, state_cache 586, chain_selector 285, consensus_manager 132
- Public `BlockchainFacade` API unchanged (behavior preserved); all workspace tests green

### S1.5-P01: genesis key removed from code + SCIP-0001 (BUG-S0-015)

- **Closed:** `genesis_keypair()` and seed string `"strangecoin-genesis-seed-2026"` **deleted** from `src/consensus/mod.rs` — node code contains no genesis secret derivation path
- `genesis.json`: field `initial_holder` → `initial_holder_pubkey` (value unchanged; testnet `EXPECTED_GENESIS_HASH` stable)
- New **SCIP-0001** `docs/SCIP/scip-0001-genesis-key-replacement.md`: seed-derived key **BURNED**; offline-generated key mandatory before mainnet freeze/block 1; only pubkey may enter `genesis.json`
- Test `tests/genesis_key.rs`: genesis validates to `EXPECTED_GENESIS_HASH` without any key in code; receiver derives from pubkey only; seed-string regression guard
- THREAT_MODEL V-31: residual updated (code closed; ops obligation via SCIP-0001); Readme testnet-only warning
- **Not in this change (ops gate):** generating the replacement offline key and updating `EXPECTED_GENESIS_HASH` — required before any public/mainnet launch

### BUG-S0-020: P02 skeletons actualized — GUI moved out of lib.rs

- **gui:** `WalletApp` + `impl eframe::App` (~440 lines of egui UI) **moved** from `lib.rs` into feature-gated `src/gui/mod.rs` (490 lines); new `gui::run(app)` owns `spawn_blocking` + `eframe::run_native` (ADR-0007). `lib.rs` has zero eframe/WalletApp references; gui feature compiles (`cargo check/clippy --features gui` — first compile-check of this feature in repo CI history)
- **api:** stale `// TODO: P15+ наполнит` replaced with documented Stage 4 deferral (ROADMAP3 Dev-experience; ARCHITECT3 §3.10/§10.6 `crates/strangecoin-api`)
- **cli / governance:** not stubs — `--print-genesis-hash` works (BUG-S0-009); governance is a re-export of core SCIP (S1-P05); both got clarifying doc comments
- Closes **BUG-S0-020**; retro-stage0.md untouched per BUG-S0-006 precedent (decisions live in the bugfix catalog)

### Not in this change

- ~~BUG-S0-012 (`state_root == [0;32]` opt-out)~~ — **fixed 2026-10-11** (BUG-S1-002 / SCIP-0002)
- ~~BUG-S0-013 (`verify_block_stateless` post-root)~~ — **fixed 2026-10-11** (BUG-S1-003)
- ~~BUG-S0-015 (genesis key)~~ — **fixed 2026-10-08** (S1.5-P01); ops residual tracked in SCIP-0001
- ~~BUG-S0-020 (P02 skeletons)~~ — **fixed 2026-10-08**; Stage 4 will still move api/gui into dedicated crates (ARCHITECT3 §10.6)

### BUG-S0-023: fuzzing on CI — 10-minute cargo-fuzz job (S1.5-P07)

- CI job `fuzz-canonical-decode` in `.github/workflows/ci.yml`: ubuntu-latest, nightly, cargo-fuzz **0.13.2** (pinned), `cargo fuzz run canonical_decode -- -max_total_time=600 -rss_limit_mb=2560` on **every push/PR**; crash → job fail + `fuzz/artifacts/` upload (30-day retention)
- Local fallback soak **measured 600 s run (2026-10-09)**: 25,947,107 inputs / 0 panics — the S1-P19 checklist's «10-minute run without crashes» (evidence: `docs/stage1/STAGE1_SUMMARY.md` §3; `fuzz/README.md` results table)
- `fuzz/README.md`: CI section + results table; the previously claimed «10-min / 28,744,131 inputs» (no verification-log counterpart) superseded by the measured run
- `docs/security/THREAT_MODEL.md` §7/§8.4: cargo-fuzz obligation updated — CI job exists; residual = first CI run pending
- Hygiene: `fuzz/target/` gitignored; `fuzz/Cargo.lock` tracked (reproducible fuzz builds)
- Closes **BUG-S0-023**; residual: outcome of the first `fuzz-canonical-decode` run on GitHub Actions to be recorded in `fuzz/README.md`

### BUG-S1-001: first release pipeline run — tag `v0.0.1-rc1` (2026-10-10)

- Pre-flight fixes to `.github/workflows/release.yml` (commit `a830c51`) that would have failed the first run:
  - `aggregate-hashes`: removed `merge-multiple: true` (all 6 `hash.txt` flattened into one dir → 5 of 6 overwritten; glob matched nothing → empty SLSA subjects); added `wc -l == 6` guard
  - `base64-subjects` now base64-encoded per `slsa-github-generator@v2.1.0` contract (was raw text → provenance job would fail)
  - `RUSTFLAGS`: `$GITHUB_WORKSPACE` (not shell-expanded in `env:` — silent no-op) → `${{ github.workspace }}`
  - Retired `macos-13` runner → `macos-latest` + `x86_64-apple-darwin` target
  - Hygiene: `if-no-files-found: error`, OS-gated uploads, `hash.txt` excluded from signing/assets, published `SHA256SUMS.txt`
- Tag `v0.0.1-rc1` → run [38071514479](https://github.com/Reider85/strangecoin/actions/runs/38071514479) **green** (6 matrix builds + aggregate + sign + SLSA L3 provenance + release; 31 assets)
- Independent verification: local SHA256 match (windows/linux x86_64), `cosign verify-blob` = `Verified OK`, `slsa-verifier` = `PASSED` @ commit `a830c51`
- Evidence in `docs/security/REPRODUCIBLE_BUILDS.md` §Verified Release Runs (also fixed 3 stale `anomalyco/strangecoin` links → `Reider85/strangecoin`)
- Closes **BUG-S1-001** (BUG-S0-005 continuation): invariant #22 → ✅ (`INVARIANTS_ENFORCED.md`); `STAGE1_SUMMARY.md` §6.4 closed; THREAT_MODEL V-33 closed

### BUG-S1-002: mandatory state_root commitment (2026-10-11)

- **Breaking (consensus, pre-mainnet):** the unconditional zero-`state_root` opt-out is **removed**. Non-genesis blocks with `state_root == [0u8; 32]` are now **rejected** on mainnet/testnet; no config can re-enable them there. Activation per `docs/SCIP/scip-0002-state-root-enforcement.md` (Draft; `activation_height: 0`, `consensus_version` unchanged at 1 — a version bump would have broken legacy regtest chains harder than the state-root rule)
- `Config.allow_zero_state_root: Option<bool>` — network-aware default: unset → `true` on regtest (network_id 3), `false` on mainnet/testnet; `Config::validate` refuses `Some(true)` outside regtest; plumbed as `Blockchain.allow_zero_state_root` → `BlockView.allow_zero_state_root` (builder `.with_allow_zero_state_root`, secure-by-default `false`)
- Core `root_after(state, block, allow_zero_state_root)`: zero root accepted only for genesis (`index == 0`, invariant #19 exemption) or the explicit regtest opt-in; otherwise `Err(StateRootMismatch)`
- **Node-built blocks now commit to real state roots:** `mine_block_inner` computes the post-state root before sealing (unapplicable mempool tx aborts mining); `create_grant_block` likewise. Genesis keeps a zero root (exempt); `genesis.json` / `EXPECTED_GENESIS_HASH` untouched
- **No destructive DB migration:** rewriting stored `state_root` values would change block hashes and break the `previous_hash` chain — legacy regtest DBs stay valid via the regtest default of the flag (rationale in SCIP-0002 §Migration)
- Tests: core `tests/state_root.rs` (9: + zero-root reject, genesis exempt); `tests/block_executor.rs` (14: + strict reject / opt-in accept); e2e `tests/state_root.rs` (6: + strict adopt reject, mine/grant commit); `src/config.rs` unit tests (4: default resolution, override, mainnet/testnet reject, regtest accept)
- Hygiene (clippy-gate enablers, pre-existing lints in untouched files): `address.rs` redundant `matches!`, `merkle.rs` redundant closures/`vec!`, `consensus_proptest.rs` redundant import + OR-pattern range
- Closes **BUG-S1-002** (BUG-S0-012 continuation): invariant #19 → ✅ (`INVARIANTS_ENFORCED.md`, residual count 0); `STAGE1_SUMMARY.md` §6.5 п.5 closed, criteria #2/#12 updated; THREAT_MODEL V-35 zero-root vector closed

### BUG-S1-003: stateless verifier recomputes the post-state root (2026-10-11)

- `verify_block_stateless` no longer stops at pre-state proofs: it now **recomputes the post-state root from the parent root, the witness proofs and the applied block** (S1-P07 КГ, invariant #19) and compares it with the header commitment — `Err(PostStateRootMismatch { expected, got })` on mismatch. A light client can no longer be fed an arbitrary `state_root` (BUG-S0-013 exploit closed)
- New `SparseMerkleTrie::root_after_updates(pre_root, updates)` — mulproof update for the depth-256 SMT: verifies each pre-proof against the pre-root, seeds the node map from the proofs, overwrites the updated leaves with their post-images, recomputes the ancestor chains bottom-up. Untouched sibling subtrees keep their pre-image hashes anchored to `pre_root`, so an **untouched account cannot diverge** in the committed post-state (stronger than the catalog's literal Option A, which would only have verified post-proofs for touched accounts)
- Witness coverage guard: every address in `collect_touched_addresses(block)` must be present in `witness.proofs` (`Err(WitnessVerificationFailed)`) — `apply_block` on a partial state would otherwise default a missing account to `(0, 0)`
- Genesis exemption mirrors `root_after` / SCIP-0002: `index == 0 && state_root == [0;32]` skips the comparison; a non-genesis zero root can never match the recomputed value and is rejected
- **Witness format unchanged** (no new fields, no size doubling); full-node validation paths untouched; no new SCIP (stateless API only; witness is not yet on the wire — Stage 2+)
- New `CoreError::PostStateRootMismatch` + node-side mapping in `src/error.rs`
- Tests: core `sparse_merkle.rs` unit (8: single-key, overlapping key paths, pruned post, absent→present, invalid proof, wrong pre-account, empty updates, 64-account scatter) + proptest roundtrip; integration `tests/witness.rs` (6: forged root, untouched-account tamper in post-commitment, zero-root non-genesis, missing touched address, genesis exempt + forged genesis root, + proptest bit-flip)
- Closes **BUG-S1-003** (BUG-S0-013 continuation): stateless post-root gap → ✅; THREAT_MODEL V-36 mitigation now matches the code; `STAGE1_SUMMARY.md` §6.5 п.5 + criterion #1 caveat updated

### BUG-S1-005: per-message + per-type rate limiting (2026-10-11)

- **P13 enforcement gap closed:** the rate limiter ran only at TCP-accept time — a long-lived peer could stream unlimited messages through one connection. Every inbound message in the `handle_connection` request loop now goes through `RateLimiter::check_class` (total + per-class bucket); exceeding either bans the peer (5 min) and closes the connection
- New `MessageClass { GetHeaders, GetBlocks, ChainGossip, Other }` + `CLASS_LIMITS` (same 10 s window): GetHeaders=100, GetBlocks=100 (legit headers-first sync unaffected), ChainGossip=30, Other=30 (junk/legacy floods banned early without starving other classes). `PeerCounter` gained per-class counters, reset with the window; shared ban/window bookkeeping factored into `with_checked_counter`
- New `classify_request(&[u8])` (`src/lib.rs`): 0x01→GetHeaders, 0x02→GetBlocks, `UPDATE_BLOCKCHAIN:`→ChainGossip, else→Other. The per-message check runs **after** a successful read (classification needs the message bytes; idle timeouts no longer consume tokens) — the catalog suggested before-read; deviation recorded in `bugfixes-stage1.md`
- Old `check(addr)` (total-only) kept for the pre-HELLO accept gate, outbound sync rounds and existing callers (`network_id.rs`, `sync_engine` inbox-overflow bans)
- Tests: `rate_limiter.rs` unit (8: + per-class flood→ban, class isolation, window reset clears class counters, ban shared across `check`/`check_class`); integration `tests/rate_limit.rs::per_message_flood_bans_peer_on_single_connection` — one TCP connection, 200 junk messages <1 s → server closes (EOF/RST) + `rate_limiter.check(client_addr)` errs
- Docs: invariant #17 updated (`INVARIANTS_ENFORCED.md`); THREAT_MODEL V-01 Stage 1 amendment + V-17 partial + test-map rows; `bugfixes-stage1.md` status → fixed
- Residual / Stage 2-P03: buckets keyed by full `SocketAddr` (per-ephemeral-port, not per-IP); `CLASS_LIMITS` hard-coded; `RateLimiter` moves into `strangecoin-net` with the network-crate migration
- Closes **BUG-S1-005**: P13 «ban mid-flood» expectation met end-to-end; no wire-format or consensus change (no new SCIP)

### BUG-S1-006: block + per-transaction size checks in `validate_and_apply` (2026-10-11)

- **Invariant #7 / P12 enforcement gap closed:** `MAX_BLOCK_SIZE` (4 MiB) and `MAX_TX_SIZE` (256 KB) were checked only at the wire (`parse_blocks`) and whole-chain scan (`state_cache::validate_chain`) — a `ChainSnapshot` adopted via `adopt_candidate`/`commit_block` bypassed them at the validation layer
- `validate_and_apply` now rejects first-thing: serialized block (`serialize_block`, canonical wire metric) > `MAX_BLOCK_SIZE` → `SizeLimitExceeded("block")`; any signed tx (`serialize_transaction_signed`) > `MAX_TX_SIZE` → `SizeLimitExceeded("transaction")` (unconditional — the grant-block exemption covers signatures, not sizes). Both with `warn!` logs; constants reused from `network::protocol` (same pattern as `state_cache.rs`); `commit_block` inherits the check via `validate_and_apply`
- Tests (`tests/block_executor.rs`, 3 new): 5 MiB-coinbase block → `SizeLimitExceeded("block")`; signed 300 KB-receiver tx inside a sub-4 MiB block → `SizeLimitExceeded("transaction")`; positive — ~3.1 MiB block (coinbase + 13 signed transfers, each tx < 256 KB) applies with balances intact
- Docs: invariant #7 locations + tests updated; THREAT_MODEL V-13 mitigation; `bugfixes-stage1.md` status → fixed
- No new SCIP: completing the already-declared invariant #7 / P12 limits — wire constants unchanged, every wire-accepted block was already ≤ 4 MiB (no chain-split risk); only the internal validation path was closed
- Closes **BUG-S1-006** (High, audit/P12)

### BUG-S1-015: offline genesis keygen tooling — ops gate remains (2026-10-14)

- New `examples/generate_offline_genesis_key.rs`: generates a fresh secp256k1 key (`SecretKey::new(&mut OsRng)`); stdout = compressed pubkey only (33 bytes, `0x`-hex, one line — safe to redirect to `genesis_pubkey.txt`); private key hex → optional file argument via `create_new(true)` (never overwrites) or stderr with a warning banner when omitted; the secret never touches stdout
- `docs/SCIP/scip-0001-genesis-key-replacement.md` §4: Rust example is now the **primary** offline path; openssl path demoted to alternative; Current-state + Reference Implementation updated
- Docs: `STAGE1_SUMMARY.md §6.1` (tooling noted, status stays 🟡); THREAT_MODEL V-31 residual + test-map row; `bugfixes-stage1.md` status → partially fixed (tooling) / open (ops)
- **Not in this change (human ops, air-gapped machine):** running the example for the real mainnet key, vaulting the privkey, replacing `genesis.json:initial_holder_pubkey`, recomputing `EXPECTED_GENESIS_HASH`, tagging `v1.0.0-mainnet-freeze` — required before mainnet freeze/block 1 (SCIP-0001 §3)
- Partially closes **BUG-S1-015** (tooling side; ops keygen remains the mainnet blocker)

## 1.1.0 — Stage 1 (core extracted + Verkle + headers-first)

**Status**: Complete — verified by S1-P22; tag `v1.1.0-stage1`
**Date**: 2026-10-04
**DoD evidence**: `docs/stage1/STAGE1_SUMMARY.md`

### S1-P01: consensus — grant blocks behind regtest-only flag

- Added `Config.allow_grant_blocks` (default false; true only for regtest / legacy DB migration)
- `validate_chain`: grant exception (`block.index != 1`) and magic-string sender skips run **only** when the flag is true
- `create_grant_block` returns typed `GrantBlocksDisabled` + warn when disabled
- Magic-strings removed from the normal consensus path
- Tests: `tests/grant_flag.rs` (4)

### S1-P02: core — strangecoin-core crate + serialize (+ADR-0008)

- Cargo workspace `members = [".", "crates/strangecoin-core"]`, `resolver = "2"`
- Moved `serialize.rs` (canonical blake3 codec, txid) into `strangecoin-core`; golden vectors in `crates/strangecoin-core/tests/serialize_golden.rs`
- Stub `economics/fee_market.rs` (Stage 5)
- ADR-0008: RocksDB planning instead of redb/sled

### S1-P03: core — consensus rules + economics

- Moved consensus (chain_id, U256, retarget, MTP, CURRENT_CONSENSUS_VERSION) and `economics/emission.rs` into core
- Property tests → `crates/strangecoin-core/tests/consensus_proptest.rs`
- Core stays 0 I/O (no fs/net/tokio/leveldb)

### S1-P04: core — pure state apply/unapply

- `State`, `apply_block`, `unapply_block` in `crates/strangecoin-core/src/state.rs` (pure, no I/O)
- Property tests: round-trip `unapply(apply(s,b),b) == s` (invariant #4)
- Monolith apply paths delegate to core where applicable

### S1-P05: core — governance skeleton (SCIP + consensus_version + activation height)

- `crates/strangecoin-core/src/governance/scip.rs`: ScipDocument, ConsensusRules, activation-by-height
- `consensus_version: u32` in block header; `CURRENT_CONSENSUS_VERSION = 1`
- Canonical serialization bumped (format_version); golden vectors updated
- `docs/SCIP/README.md` + `docs/SCIP/scip-0000-process.md`
- Tests: `tests/consensus_version.rs`, core scip activation tests

### S1-P06: core — Verkle Trie + block.state_root (+ADR-0006)

- `crates/strangecoin-core/src/state/verkle.rs`: deterministic state commitment
- `block.state_root` in header; invariant #19 enforced in validation
- ADR-0006: Verkle Trie vs SMT
- Tests: core `tests/state_root.rs`, e2e `tests/state_root.rs`

### S1-P07: core — StateWitness + stateless verification

- `state/witness.rs`: `build_witness`, `verify_block_stateless`, AccountProof
- Tamper / wrong-parent-root / proptest coverage in `crates/strangecoin-core/tests/witness.rs`

### S1-P08: core — merkle tx_root in block header

- `merkle_root` / `compute_tx_root` in serialize; `tx_root` field in Block
- `validate_tx_root` in consensus; golden vectors updated
- Tests: `crates/strangecoin-core/tests/merkle.rs`

### S1-P09: node — EventBus (crossbeam) (+ADR-0009)

- `src/events.rs`: multi-subscriber bus (BlockApplied, BlockReorged, TxAccepted, TxRejected, StatePersisted, …)
- ADR-0009 written before code

### S1-P10: node — tokio runtime (+ADR-0007)

- tokio introduced for new subsystems; legacy mining/network threads remain until Stage 2
- ADR-0007; `tests/two_clients.rs::node_runs_on_tokio_and_shuts_down_cleanly`

### S1-P11: blockchain — chain_selector + deterministic tie-breaking

- `src/blockchain/chain_selector.rs` + core ChainSelector: **work → earliest timestamp → lowest hash**
- `docs/spec/fork_choice.md`
- Proptests: `tests/chain_selector_proptest.rs`

### S1-P12: blockchain — block_executor + state_cache

- `block_executor.rs`: single validate+apply path (no tip selection, no storage writes)
- `state_cache.rs`: balances/nonces reader-writer + `rebuild_from_chain` (invariant #1)
- Tests: `tests/block_executor.rs`, `tests/state_cache.rs`

### S1-P13: blockchain — facade + consensus_manager (5-component split)

- `blockchain_facade.rs`: sole public entry point for chain adoption/reads
- `consensus_manager.rs`: consensus phase/version by height
- Split complete: chain_selector, block_executor, state_cache, facade, consensus_manager

### S1-P14: network — network_id in genesis + HELLO

- `network_id` in genesis and HELLO handshake; foreign networks rejected/banned
- Constants: mainnet=1, testnet=2, regtest=3

### S1-P15: core — bech32 addresses with network HRP

- `encode_address` / `decode_address` (bech32m, 33-byte compressed pubkey)
- HRP: `sc1` / `tsc1` / `rsc1`; base64 addresses eliminated from core
- Legacy base64 migration path on DB open in facade
- Tests: address unit tests + `tests/two_clients.rs::bech32_address_transfer`

### S1-P16: network — headers-first sync

- Binary wire protocol: GET_HEADERS/HEADERS/GET_BLOCKS/BLOCKS (tags 0x01..0x04)
- Header codec, cumulative work, `plan_best_branch`, download-then-adopt
- Pre-P16 peers fall back to legacy GET_BLOCKCHAIN
- Tests: `tests/sync_headers.rs`

### S1-P17: mempool — replace-by-fee

- RBF_MIN_DELTA_BPS, find_replaceable, MAX_RBF_REPLACEMENTS; deterministic rules
- Tests: `tests/rbf.rs`

### S1-P18: node — SyncEngine inbox (+ADR-0010)

- `src/network/sync_engine.rs`: single consumer of incoming chain data
- Bounded lanes, dedupe, backpressure (drop/ban)
- Network no longer calls `adopt_candidate` / `apply_tx` / `save_state` directly
- Tests: `tests/sync_engine.rs`

### S1-P19: tests — Stage 1 matrix + first fuzz target

- Integration matrix: state_root, events (3 subscribers), network_id, RBF, facade/bech32 updates
- `fuzz/fuzz_targets/canonical_decode.rs` + `fuzz/README.md`
- cargo-fuzz not runnable on Windows dev host (recorded); fallback soak found + fixed OOB panic in `deserialize_block`
- Soak: 474,380 inputs / 0 panics (10 s smoke; the «10 min / 28,744,131» figure previously listed here had no verification-log counterpart — superseded by the measured 2026-10-09 600 s run, BUG-S0-023)

### S1-P20: docs — invariants re-audit

- `docs/stage1/INVARIANTS_ENFORCED.md`: all 22 invariants with Stage 1 enforcement locations
- Invariants #19 (state root) and #21 (consensus versioning) enforced for the first time
- Network modules cleaned to facade-only coupling

### S1-P21: security — threat model update

- `docs/security/THREAT_MODEL.md` → v3.0: Stage 1 vectors V-34..V-42 (headers-first, state_root, witness, tx_root, consensus_version, network_id, RBF, inbox, HRP)
- `docs/security/INCIDENT_RESPONSE.md` → v3.0: Stage 1 alert sources + SLA
- Residual risks documented (zero state_root opt-in, cargo-fuzz host, TLA+ coverage)

### S1-P22: DoD verification + tag

- `docs/stage1/STAGE1_SUMMARY.md`: 15/15 DoD criteria with evidence
- `crates/strangecoin-core/src/vm/traits.rs`: `VmExecutor` trait declaration (Stage 1.5; no runtime)
- Version sync 1.1.0 (Cargo.toml root + core, Changelog, AGENTS.md)
- Verification: `cargo test --workspace` green; `cargo clippy --all-targets -- -D warnings` green; fuzz smoke green
- Annotated tag `v1.1.0-stage1` (Gate Stage 1.5)

---

## 1.0.0 — Stage 0 (Sanitized Prototype)

### P25: Bug bounty + ADR-0003 (hybrid PoW→PoS) (2026-09-17)

- Created `docs/ADR/0003-hybrid-pow-pos.md` — hybrid PoW (Stage 0–6) → PoS (Stage 7+) migration decision
- Created `docs/security/BOUNTY.md` — bug bounty program: scope, 4 reward tiers ($500/$1k/$10k/$100k), 90-day disclosure, Immunefi setup (tier count corrected 2026-10-13, BUG-S1-013: delivered BOUNTY.md had 4 tiers, not the 3 originally planned in P25)
- Created `docs/security/SECURITY.md` — security contacts, PGP key placeholder, 48h SLA, safe harbor policy

### P24: Reproducible builds (2026-09-17)

- Added `[profile.release]` with LTO, single codegen unit, symbol stripping for deterministic builds
- Created `.github/workflows/release.yml` — release pipeline triggered on `v*` tags
  - Builds 6 targets: Linux x86_64/aarch64, macOS x86_64/aarch64, Windows x86_64/aarch64
  - `RUSTFLAGS="--remap-path-prefix"` strips build paths for reproducibility
  - SHA256 checksums for each artifact
  - SLSA Level 3 provenance via `slsa-github-generator`
  - Keyless cosign signatures (Sigstore/OIDC)
- Created `docs/security/REPRODUCIBLE_BUILDS.md` — verification instructions

### P23: TLA+ consensus spec skeleton

- Created `docs/spec/consensus.tla` with safety properties (NoDoubleSpend, NoInflation, AllTxSigned, NonceMonotonic, ChainContinuity) and liveness
- Created `docs/spec/consensus.cfg` for TLC model checker
- Created `docs/spec/README.md` with verification instructions

### ~~P22: Threat Model (STRIDE)~~ — NOT COMPLETED IN STAGE 0

- **Entry corrected:** P22 was NOT completed during Stage 0. This changelog entry was added prematurely (commit "docs: add CHANGELOG.md" predates any THREAT_MODEL.md file).
- P22 is executed in **D02** (debt prompt, see `analytics/prompt-stage1.md`).
- Files `docs/security/THREAT_MODEL.md` and `docs/security/INCIDENT_RESPONSE.md` are created in D02 commit.

### D03: DoD-verification + version sync + tag (2026-09-28)

- Fixed `.github/workflows/release.yml`: added `aggregate-hashes` job for SLSA provenance, added 6th target (`aarch64-pc-windows-msvc`)
- Cleaned repository: removed `test.md`, `.idea/`, `.codebuddy/`, `.opencodeignore` from tracking; `Cargo.lock` now tracked
- Synchronized version to `1.0.0` across `Cargo.toml`, `Changelog.md`, `AGENTS.md`
- Created `docs/stage0/CRITICAL_ISSUES_CLOSED.md` — 13 issues from ARCHITECT2 §1.1 with honest statuses
- Created `docs/stage0/INVARIANTS_ENFORCED.md` — 22 invariants from ARCHITECT3 §5 with enforcement locations
- Created `docs/stage0/STAGE0_SUMMARY.md` — Stage 0 completion summary with Stage 1 obligations
- Tag `v1.0.0-stage0`
