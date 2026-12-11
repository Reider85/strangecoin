# Metrics / наблюдаемость узла — S4-core-P08

Status: Implemented (Stage 4 core track). Источник: `analytics/prompt-stage4.md` §S4-core-P08.
Консенсус не затрагивается: все метрики — наблюдение, никаких решений по цепи и никаких
`SystemTime::now()` / RNG в consensus-путях.

## 1. Конфигурация

```toml
[metrics]
enabled = false   # по умолчанию выключено; явный opt-in оператора
port = 9595       # loopback 127.0.0.1, должен отличаться от rpc/ws/explorer/indexer
otlp_endpoint = "http://127.0.0.1:4317"  # BF-S4-P04: опциональный OTLP/gRPC коллектор
```

`otlp_endpoint` по умолчанию отсутствует — работает только локальный span ring. Валидация в
`Config::validate` — fail-at-load (порт ненулевой и не коллидирует с другими листенерами;
endpoint — http(s) URL без пробелов), включая выключенный режим (прецедент `[rpc]`/`[explorer]`).
Миграция config.json →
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
| `sync_rounds_total` | counter | sync-task loop (ADR-0007) |
| `sync_status` | gauge | `NodeEvent::SyncProgress`: 0=idle, 1=bootstrapping, 2=synced, 3=stale |
| `tip_lag_blocks` | gauge | `max(0, remote_height - local_height)` из того же события (height-derived, без wall clock) |
| `indexer_cursor_height` / `indexer_available` | gauge | `IndexerStore::cursor()` при `[indexer] enabled`; иначе `available=0` |
| `faucet_available` | gauge | `record_faucet_health(bool)` после реальной проверки `/status` или `/fund` в том же процессе; без подключённого handle остаётся `0` (причина в help-строке) |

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
`tracing_subscriber::registry()` и `SdkTracerProvider`. Всегда подключён **локальный** SpanExporter
(структурные `tracing::debug!` + bounded ring на 256 span'ов для тестов); при заданном
`[metrics] otlp_endpoint` дополнительно подключается OTLP/gRPC batch-экспортер (`grpc-tonic`).

BF-S4-P04 инструментированы три точки: `block_executor.apply` (`validate_and_apply`),
`sync_engine.round` (`Node::sync_blockchain`, вложенный `sync_engine.wire` в `strangecoin-net`)
и `acp::handler` (`AcpHandler::handle`). Каждый span несёт **явное поле `trace_id`**,
детерминированно выведенное из доменных данных (`blake3(domain ‖ key)`, 16 hex-символов):
хэш блока для apply, `network_id:local_tip` для раунда, дайджест кадра для ACP. Это
даёт корреляцию между спанами одного логического события без системных часов, RNG и без
изменения wire-формата. Это **не** автоматическая W3C `traceparent`-пропагация: OTel `trace_id`
у независимых root-спанов различается, а поле `trace_id` хранится в ring как третья колонка
`name:otel_trace_id:correlation` (юнит-тест проверяет общий correlation у трёх спанов).

OTel-подписчик ставится после загрузки `config.toml` (endpoint нужен до сборки провайдера),
поэтому ранние логи до этой точки в OTel-режиме не выводятся — FBP-9. В OTel-режиме логи идут
в stderr (включая `--mcp-stdio`), чтобы не портить stdout протокола.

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
5. `sync_percent` не фабрикуется: вместо него `sync_rounds_total`; BF-S4-P04 добавил
   `sync_status` и `tip_lag_blocks` из `NodeEvent::SyncProgress` (удалённая высота берётся
   из скачанного кандидата, а не из отброшенного HELLO). Старый маркер `tip_lag_available` удалён.
6. Локальный exporter (debug + ring) сохраняется всегда; OTLP-сеть включается только при
   явном `[metrics] otlp_endpoint`. Живой коллектор в локальной верификации отсутствует —
   проверяется только сборка exporter'а и валидация endpoint'а (CI-only transport).
7. `faucet_available` остаётся `0` без подключённого в-process handle: faucet — отдельный бинарь,
   у узла нет его состояния. При подключённом handle значение меняется только после реального
   `GET /status` / `POST /fund`; реальный health всегда доступен через `GET /status` faucet'а.
8. CF size — RocksDB `estimate-live-data-size` (оценка движка), не точный `du` файлов.
9. BF-S4-P04: `opentelemetry-otlp =0.31.0` pinned в той же линейке, что `opentelemetry_sdk`
   (bump — только по pin policy); OTel-подписчик ставится после config load, ранние логи теряются.
   Претензия аудита про «битый `rate(...])`» в dashboard не воспроизвелась: все `rate()` уже
   имели `[5m]` и в HEAD, и в коммите `8678ecd`; исправлен реально невалидный wildcard в
   имени метрики (`__name__=~"..."`) и добавлены переменные `datasource`/`job`/`instance`.

## 6. Верификация

- `cargo test --workspace` (metrics unit: determinism/counters, config defaults/validation;
  root e2e `tests/metrics.rs` с реальным подпроцессом узла).
- `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check`.
- `cargo check --features metrics,metrics-otel` — отдельная проверка OTel-ветки (не default).
- `cargo test --features metrics,metrics-otel --lib metrics_otel` — span-корреляция в ring.
- `python scripts/dev/check_promql.py` — CI-гейт `source-gates` (parser-stub вместо promtool;
  promtool в репозиторий не вводится).

## 7. Evidence

BF-S4-P04 (локально, Windows host): `cargo check --workspace`, `cargo test --workspace` (чанками),
`cargo clippy --all-targets -- -D warnings`, `cargo test --features metrics,metrics-otel --lib metrics_otel`,
`python scripts/dev/check_promql.py` — зелёные. Прогон OTLP против живого коллектора и CI-джобы
 локально неверифицируемы (нет коллектора и `gh`).
