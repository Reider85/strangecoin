# Metrics / наблюдаемость узла — S4-core-P08

Status: Implemented (Stage 4 core track). Источник: `analytics/prompt-stage4.md` §S4-core-P08.
Консенсус не затрагивается: все метрики — наблюдение, никаких решений по цепи и никаких
`SystemTime::now()` / RNG в consensus-путях.

## 1. Конфигурация

```toml
[metrics]
enabled = false   # по умолчанию выключено; явный opt-in оператора
port = 9595       # loopback 127.0.0.1, должен отличаться от rpc/ws/explorer/indexer
```

Валидация в `Config::validate` — fail-at-load (порт ненулевой и не коллидирует с другими
листенерами), включая выключенный режим (прецедент `[rpc]`/`[explorer]`). Миграция config.json →
config.toml пишет `[metrics]` по умолчанию (listener off).

`GET /metrics` — read-only, `text/plain; version=0.0.4; charset=utf-8`; любой не-GET → 405.
Graceful shutdown через общий `Arc<AtomicBool>` (100 ms poll), как у остальных opt-in listener'ов.

## 2. Метрики

Префикс `strangecoin_`. Все счётчики/гистограммы — с начала процесса (restart = сброс).

| Имя | Тип | Источник |
|-----|-----|----------|
| `peers_connected` / `peers_known` / `peers_banned` | gauge | `PeerManager::{connected_peers, all_peers_sorted, is_banned}` |
| `peer_score_bucket_{lt_m1,lt_0,lt_025,lt_05,lt_1}` | gauge | накопительные счётчики по фиксированным порогам из `PeerRecord`, до 1024 записей за scrape |
| `peer_bans_total` / `peer_warns_total` | counter | `TickReport` peer-maintenance (`src/lib.rs`) |
| `mempool_txs` | gauge | `BlockchainFacade::mempool_len()` |
| `mempool_evictions_total` | counter | `NodeEvent::TxRejected{reason:"Replaced"}` (RBF) |
| `blocks_applied_total` / `reorgs_total` / `tx_accepted_total` / `tx_rejected_total` / `state_persisted_total` / `mining_finished_total` | counter | `EventBus` → async bridge |
| `tip_height` | gauge | `chain_snapshot().len()-1` |
| `block_time_seconds` | gauge | дельта `Block.timestamp` последних двух блоков (height-based, без wall clock) |
| `gas_used_tip` | gauge | сумма `tip_receipts()[].gas_used` (только tip — receipts не персистятся) |
| `storage_cache_hits` / `storage_cache_misses` / `storage_cache_capacity` | gauge | `CachedEngine::cache_stats()` через `StorageEngine` default-метод |
| `storage_cf_<cf>_size_bytes` ×7 | gauge | RocksDB `rocksdb.estimate-live-data-size` для каждой CF |
| `rpc_requests_total` / `rpc_errors_total` / `rpc_request_duration_seconds` | counter/histogram | обёртка `execute_one` (`strangecoin-api`) |
| `mcp_requests_total` / `mcp_errors_total` / `mcp_request_duration_seconds` | counter/histogram | `McpServer::handle` (`strangecoin-mcp`) |
| `acp_accepted_total` / `acp_rejected_total` / `acp_duration_seconds` | counter/histogram | `AcpHandler::handle` (`strangecoin-net`, `AcpMetricsSink`) |
| `sync_rounds_total` | counter | sync-task loop ( ADR-0007 ) |
| `indexer_cursor_height` / `indexer_available` | gauge | `IndexerStore::cursor()` при `[indexer] enabled`; иначе `available=0` |
| `faucet_available` | gauge | всегда `0` — faucet отдельный процесс, узел не имеет его состояния |
| `tip_lag_available` | gauge | всегда `0` — удалённая высота из HELLO не сохраняется (честный маркер) |

Гистограммы latencies: фиксированные buckets `0.001/0.005/0.01/0.05/0.25/1.0` сек.
Distribution score — пять именованных gauge-бакетов (без динамических label'ов, чтобы
exposition был byte-identical). `Instant` используется **только** на edge-путях RPC/MCP/ACP —
никогда в консенсусе.

## 3. Детерминизм

- Регистрация метрик в фиксированном порядке; у метрик нет динамических label set'ов
  (иначе `HashMap` label order делал бы exposition нестабильным).
- Повторный `encode()` одного и того же состояния даёт byte-identical вывод (юнит-тест).
- Scrape не меняет состояние цепи; `refresh()` читает facade/peer store/engine только через
  point-get/accessors.
- EventBus-мост (`subscribe_async`, 256) — наблюдение; потеря событий при переполнении допустима
  и не влияет на консенсус.

## 4. OpenTelemetry (опционально)

Фича `metrics-otel` (не в `default`) ставит `tracing-opentelemetry` слой поверх
`tracing_subscriber::registry()` и `SdkTracerProvider` с **локальным** SpanExporter
(структурные `tracing::debug!` + bounded ring на 256 span'ов для тестов). Удалённый OTLP-
коллектор не настраивается — см. FBP-6. spans коррелируются по trace id между
`block_executor`, `sync_engine` и `acp::handler` через уже существующие `tracing`-спаны.
В OTel-режиме логи идут в stderr (включая `--mcp-stdio`), чтобы не портить stdout протокола.

## 5. Зафиксированные отклонения (FBP)

1. Экспортер — `prometheus =0.14.0` + уже запиненный `axum =0.8.9`; вместо `metrics`/`jsonrpsee`
  новых transport-стеков не вводим.
2. OTel-стек зафиксирован на `opentelemetry =0.31.0`, `opentelemetry_sdk =0.31.0`,
   `tracing-opentelemetry =0.32.0`, `tracing-subscriber =0.3.20`: более новые версии требуют
   `tracing >=0.1.43`, а 5 крейтов (`api`, `wallet`, `indexer`, `storage`, `sdk`) пинят
   `tracing =0.1.41` (BF-S3-P07 и прецеденты Stage 4). Поднятие pinn'ов — отдельный SCIP-трек,
   в этом промпте не делается.
3. Нет per-method label'ов: агрегированные счётчики детерминированы по порядку вывода
   (требование V-21 / invariant #23).
4. Счётчики не персистятся (restart = 0); это observation-only series, не источник биллинга.
5. `sync_percent` не фабрикуется: вместо него `sync_rounds_total`; `tip_lag` помечен
   `tip_lag_available 0`, т.к. удалённая высота отбрасывается в `PeerManager`.
6. OTel-экспортер локальный (debug + ring), без OTLP-сети; удалённый коллектор — Stage 4+
   residual (честная пометка в спецификации, не «живой» трейсинг в коллектор).
7. `faucet_available` всегда 0: faucet — отдельный бинарь, у узла нет его состояния;
   реальный health доступен через `GET /status` самого faucet'а.
8. CF size — RocksDB `estimate-live-data-size` (оценка движка), не точный `du` файлов.

## 6. Верификация

- `cargo test --workspace` (metrics unit: determinism/counters, config defaults/validation;
  root e2e `tests/metrics.rs` с реальным подпроцессом узла).
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check`.
- `cargo check --features metrics,metrics-otel` — отдельная проверка OTel-ветки (не default).

## 7. Evidence

(заполняется по факту прогонов в этом коммите)
