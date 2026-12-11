# THREAT_MODEL_STAGE4.md — Stage 4 Dev-Experience / AI Threats (Summary)

**Document**: `docs/stage4/THREAT_MODEL_STAGE4.md`
**Status**: Complete ✅
**Date**: 2026-12-08 (S4-VER-P01)
**Prompt**: S4-VER-P01 (`analytics/prompt-stage4.md`)
**Full model**: `docs/security/THREAT_MODEL.md` v4.0 (§1.1 — Stage 4 scope; §5b — V-43..V-52 (Stage 3 + wire extension); §5d — V-53..V-60; §5c — V-MCP-01/02; §6.4 — V-ACP-01; §6.2e/§6.3/§6.4 — coverage; §7.1e — residual)

Краткое резюме threat-векторов Stage 4 (S4-core-P01..P08, AI-P05..AI-P09,
S4-ui-P01..P04, S4-res-P01..P04): JSON-RPC/WS, MCP, ACP relay, indexer,
faucet, web SPA, npm supply-chain. Нумерация векторов — общий threat model;
инварианты — `docs/stage4/INVARIANTS_ENFORCED.md` (30/30). namespace
`V-MCP-01/02` (AI-P07) и `V-ACP-01` (AI-P08) сохраняются как кросс-ссылки
на уже зарегистрированные строки; Stage 3 `V-43..V-47` не переопределяются.

## 1. Закрытые/усиленные векторы (Stage 4 Amendment)

| # | Вектор | STRIDE | Митигация (Stage 4) | Ключевой код | Ключевой тест |
|---|--------|--------|---------------------|--------------|---------------|
| V-53 | JSON-RPC public port / write-surface abuse | Spoofing / Elevation of Privilege | `[rpc] enabled=false` default, loopback-only bind; узел не хранит ключи: `eth_sendTransaction` и keyless agent-подпись → `-32040`; Stage 5 stub'ы → `-32601`; explorer REST write → 405; валидация конфига (порты/лимиты/signer/TTL) | `src/config.rs::RpcConfig`/`default_rpc_agent_signer:163`, `crates/strangecoin-api/src/{server.rs,methods.rs,auth.rs,error.rs}`, `src/mcp_authorizer.rs` | `tests/rpc_send_raw.rs::node_signing_is_honestly_unsupported`, `tests/agent_rpc.rs::keyless_node_fails_closed_and_stubs_stay_typed`, `::agent_methods_contain_no_hardcoded_fixtures`, `crates/strangecoin-api/tests/explorer_rest.rs::write_methods_are_refused_and_cache_headers_are_honest` |
| V-54 | WebSocket / JSON-RPC flood | Denial of Service | Per-IP token bucket (injected clock) → `-32045`; `max_connections` semaphore → `-32046`; `max_batch_size=64` → `-32602`; `request_timeout_ms=5000`; детерминированные subscription id; unsubscribes | `crates/strangecoin-api/src/rate_limit.rs`, `server.rs`, `ws.rs`, `docs/spec/rpc_api.md` §6 | `tests/rpc_rate_limit.rs` (3), `tests/rpc_subscribe.rs` (2), `tests/rpc_eth_read.rs::batch_requests_preserve_order_and_are_bounded`, `tests/rpc_rate_limit.rs::malformed_payload_never_panics` |
| V-55 | MCP write-tool session abuse (= ARCHITECT V-43/V-44, AI-P07 namespace V-MCP-01/02) | Spoofing / Elevation of Privilege / DoS | Подпись каждого envelope (Ed25519, `node_id = blake3(signer)`), fail-closed `SessionAuthorizer` на `submit_tx` на stdio **и** HTTP+SSE; token bucket `-32029`, cursor-пагинация/resource caps `-32030`, `history` ≤128 с resub-hint, EventBus-кадры ≤64, write-tools недоступные → typed error | `crates/strangecoin-mcp/src/{signing.rs,session.rs,limits.rs,history.rs,stdio.rs,http_sse.rs}`, `src/mcp_authorizer.rs` | `tests/mcp_server.rs::{mcp_write_tool_real_session_authorization,mcp_response_signature,mcp_resource_size_caps,mcp_eventsubscription_frame_bounded,mcp_pagination_determinism}`, `fuzz/fuzz_targets/mcp_determinism.rs` (11 arms, CI-only) |
| V-56 | ACP relay spoofing / replay (#24/#25 на relay) | Spoofing / Tampering / Replay | Envelope auth (secp256k1 over canonical JSON), write-ahead nonce `admit_nonce` (#25) и escrow #24 до settlement; прямой, `agent_*` (:9002) и JSON-RPC (:8545) relay используют один `AcpHandler` → идентичный on-chain receipt; replay/tamper/oversize/missing-session → typed `-32050`; height-only timeout + refund | `crates/strangecoin-net/src/acp/{handler.rs,nonce.rs}`, `crates/strangecoin-core/src/escrow.rs`, `src/acp/{settlement.rs,lifecycle_notifier.rs}`, `src/storage/acp_lifecycle.rs`, `crates/strangecoin-api/src/acp_relay.rs` | `tests/agent_acp_relay.rs::{direct_and_relay_paths_yield_identical_on_chain_settlement,relay_rejects_replay_tamper_oversize_and_missing_session}`, `tests/acp_messages.rs::{acp_replay_rejected,acp_escrow_fraud_rejected}`, `tests/acp_settlement.rs::timeout_is_height_based_and_auto_refunds_once` |
| V-57 | Faucet draining (testnet/regtest) | Denial of Service / Elevation of Privilege | testnet/regtest only, mainnet fail-closed; отдельный HD hot-wallet; UTC-день 1 req/IP + 1 req/address в RocksDB; server-side captcha; balance-floor alert; loopback-only listener; wall clock — только ops-обёртка `system_clock()` | `src/faucet/{mod.rs,rate_limit.rs,config.rs,agent.rs}`, `docs/spec/faucet.md` §5 | `tests/faucet.rs::{faucet_funds_devnet_and_enforces_daily_limit,faucet_fund_agent_emits_jsonl_for_ai_p05}`, unit `src/faucet/rate_limit.rs` (4) |
| V-58 | Indexer reorg-искажение derived-данных | Tampering / Information Disclosure | EventBus-driven ingest, idempotent reindex (`delete_height_ops` до записи), reorg до common ancestor → Phase A delete → Phase B put в одном atomic batch; BE-ключения/курсор детерминированы; `INDEXER_FORMAT_VERSION=2` fail-closed с regenerate-hint; GraphQL/REST height-ordered | `crates/strangecoin-indexer/src/{service.rs,store.rs,schema.rs,graphql.rs}`, `src/indexer_bridge.rs` | `tests/indexer.rs::{event_bus_indexing_is_idempotent_and_graphql_is_deterministic,reorg_rolls_back_superseded_tail_then_reindexes}`, `crates/strangecoin-indexer/src/graphql.rs::format_version_one_is_rejected_with_regenerate_hint` |
| V-59 | Web UI XSS / CORS (explorer, agent console, faucet SPA) | Tampering / Information Disclosure | SolidJS escaping по умолчанию, никаких `innerHTML` с chain-данными; API-URL из runtime config (не из URL hostile-параметров); `[explorer] allowed_origins` + loopback-only; `npm run axe` gate (0 critical); UI-token contrast gate | `tools/explorer/web/`, `tools/agent-console/`, `tools/faucet/web/`, `tools/web-kit/`, `assets/design/tokens.toml`, `docs/spec/{ui_web,agent_console,faucet_web}.md` | CI jobs `web-ui`/`agent-console-web`/`faucet-web` (vitest 21/27/16, axe 0 critical); `crates/strangecoin-ui/tests/token_contrast.rs`, `tests/{faucet_explorer_e2e,agent_console_e2e}.rs` |
| V-60 | npm / web supply-chain | Tampering / Elevation of Privilege | Точные пины (Node `22.23.5`, npm `10.9.9`, solid-js `=1.9.20`, router `=0.15.4`, Vite `=8.4.1`, Vitest `=5.1.2`, axe `=4.9.1`, @noble/* `=2.4.0`) + закоммиченные `package-lock.json`; `npm ci` + `npm audit --audit-level=high` в CI; один Pages-деплой | `analytics/ARCHITECT.md` Stage 4 Pin Policy (`AGENTS.md`), `tools/*/package-lock.json` (3), `.github/workflows/{ci.yml,pages.yml}`, `docs/ADR/0036-web-ui-stack.md` | CI jobs web-ui/agent-console-web/faucet-web (`npm ci`, `npm audit`, `npm test`, `npm run axe`); CI-only — локально неверифицируемо (нет gh) |

**Уже зарегистрированные векторы, затронутые Stage 4 (кросс-ссылки, без renumbering):**
- **V-MCP-01/02** (= ARCHITECT §19.6 V-43/V-44; AI-P07) — усилены session-авторизацией и rate-limit/pagination — см. V-55 и `docs/security/THREAT_MODEL.md` §5c.
- **V-ACP-01** (= ARCHITECT V-44 spam / V-45 escrow fraud, **не** Stage-3 V-44/V-45; AI-P08) — real `EscrowVault` + lifecycle — см. V-56 и §6.4 общего модель.
- **V-48..V-52** (S4-res-P01/P02/P03) — wire snapshot/witness v2 — остаются в §5d общего threat model; Stage 4 VER подтверждает, что новые listener'ы не ослабили fail-closed verify.

Связанные инварианты (Stage 4 — `docs/stage4/INVARIANTS_ENFORCED.md`):
- **#27** (RPC write fail-closed) — V-53: узел не подписывает, все write/stub — typed errors.
- **#28** (MCP determinism) — V-55: output — pure function chain state, подпись детерминирована.
- **#29** (ACP replay/escrow linkage) — V-56: #24/#25 на direct + relay.
- **#30** (indexer reorg-consistency) — V-58: derived-слой согласуется с цепочкой.
- **#1/#9/#17** (rebuild-from-chain, keystore, rate limiting) — extensions Stage 4.

## 1b. Статус Stage 3 residual §1 (cross-ref)

Полный перечень Stage 4+ attack surface — `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` §1 (S3-P14). Статус после всех Stage 4 треков:

| Stage 3 §1 risk | Stage 4 status | Вектор / evidence |
|-----------------|----------------|-------------------|
| Wire snapshot sync (GET_SNAPSHOT P2P) | **Mitigated (S4-res-P01)**: Noise-XX + `Snapshot=0x10`, commitment-first, `verify_bytes`/`import_bytes`, отдельные bucket'ы + scoring; freshness по `hello.height` | V-48/V-49/V-50; ADR-0026 Amendment B; `tests/snapshot_wire.rs` (7) |
| Wire witness integration (gossip/sync relay) | **Mitigated (S4-res-P02)**: `GET_WITNESS`/`WITNESS` (`0x15/0x16`), `Witness=0x20`, stateless verify на приёме + `WitnessViolation` | ADR-0024 Amendment D; `tests/stateless_light_client.rs` (+4 wire-теста) |
| Stateless VM/contract-block verification | **Mitigated (S4-res-P03)**: witness v2 (`WITNESS_FORMAT_VERSION=2`), полные storage-sibling proofs + code preimage, `verify_block_stateless_with_vm`, capability `WitnessV2=0x40` | V-51/V-52; ADR-0024 Amendment E; `tests/stateless_vm_differential.rs` |
| Snapshot freshness/rollback | **Mitigated для wire**: `check_snapshot_header` vs max `hello.height`, `[sync] max_age_blocks`, fallback на full replay; file-mirror availability — ops-residual | V-50; `tests/snapshot_wire.rs::stale_snapshot_is_rejected` |
| Witness decoder fuzzing | **Mitigated (CI-side)**: `fuzz_targets/state_witness_decode.rs` — 15-я цель nightly; локально — stub-harness (8 входов, 0 паник) | ADR-0024 Amendment D; `fuzz/README.md`; CI-run неверифицируем |
| Deep-history witness build | **Partially mitigated (S4-res-P02)**: LRU `[sync] witness_cache_capacity` снимает повторный replay; cold-miss остаётся O(height), persistent SMT — SCIP | `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` §1; carry-over в `RESIDUAL_RISKS_STAGE5_PLUS.md` §2 |

## 2. Новый attack surface (Stage 4)

| Surface | Описание | Митигация / Status |
|---------|----------|---------------------|
| JSON-RPC (public port) | Внешний write-контракт: подмена `eth_sendTransaction`, злоупотребление подписью узла, утечка через error-сообщения | V-53: opt-in, loopback, typed `-32040/-32601/-32602/-32042`, literal-blocklist fixture-чек (7 литералов; BF-S4-P07), не blanket source-gate; signing — вне узла (SDK/wallet) |
| WebSocket floods | Подписки и батчи как канал DoS: соединения, медленные читатели, событийный шторм | V-54: token bucket + `max_connections` + batch cap + timeout, bounded EventBus-кадры на MCP-стороне |
| MCP write-tools / session abuse | Долгоживущие stdio/HTTP+SSE сессии с write-инструментами; подмена signer, replay кадров, бесконечная история | V-55 (V-MCP-01/02): fail-closed `SessionAuthorizer`, подпись+verify envelope, height-based TTL, cursor/nextCursor, caps + token bucket |
| ACP relay spoofing | Агент шлёт relocation через `:9002`/`:8545`, минуя direct handler; replay nonce, подмена escrow txid, oversize | V-56: единый `AcpHandler` на всех путях, nonce write-ahead, receipt-checked `RealEscrowVault`, typed reject/session auth |
| Faucet draining | Множественные IP/адреса, повторные запросы, перерасход hot-wallet | V-57: UTC-день per-IP+per-address в RocksDB, captcha, balance-floor, mainnet fail-closed, testnet/regtest only |
| Indexer reorg-искажение | GraphQL/REST отдают данные удалённой ветки при реорге; рассинхрон курсора | V-58: атомарная Phase A/B, idempotent reindex, format guard, height-ordered; residual — ACP-lifecycle проекции не ревертируются (derived UI, FBP) |
| Web UI XSS / CORS | Chain-данные и ACP-payload в DOM; злоумышленный API-URL; кросс-origin чтение | V-59: SolidJS escaping, runtime config, `allowed_origins`, axe gate; ручная проверка focus/keyboard — PR checklist (FBP) |
| npm supply-chain | Подмена версий transitive-зависимостей SPA, компрометация сборки Pages | V-60: exact pins + lockfiles, `npm ci`, `npm audit --audit-level=high` в CI; Pages deploy — CI-only |

## 3. Determinism (Stage 4 checklist)

Чек-лист из `analytics/prompt-stage4.md` S4-VER-P01 task 4 + AGENTS.md
§Stage 4 Determinism Checklist; применён ко всем Stage 4 промптам, создающим
новый surface (RPC/MCP/ACP/indexer/faucet/SDK/devnet/web).

- **RPC golden-ответы**: те же входы → byte-identical JSON (BTreeMap-ordered), sequential subscription id, chain-derived `timestamp` из `BlockHeader`; token bucket — чистый `try_consume_at(key, now_ms)` с инжектируемым clock. Evidence: `tests/rpc_eth_read.rs::repeat_reads_are_byte_identical_and_errors_are_typed`, `docs/spec/rpc_api.md` §6.
- **MCP byte-identical**: N=3 servers, canonical JSON, Ed25519 RFC 8032, cursor/height-keyed history; `SystemTime` отсутствует в tool handlers, `Instant::now()` — только metrics/rate-limit edge. Evidence: `tests/mcp_server.rs::mcp_determinism_3_nodes`, `crates/strangecoin-mcp/tests/determinism.rs` (2), fuzz 11 arms.
- **ACP height-based timeouts**: `sweep_timeouts_at(height, cadence)` и `[acp] lifecycle_sweep_every_blocks`, `tokio::interval` — только wake-up; relayer-подkey из node seed; `task_hash = blake3(canonical_json(task_spec))`. Evidence: `tests/acp_settlement.rs::timeout_is_height_based_and_auto_refunds_once`, `src/storage/acp_lifecycle.rs::sweep_is_height_only_and_excludes_index_and_terminal_states`.
- **Indexer height-ordered**: BE-ключения, lexicographic == numeric order, `encode_cursor(height, tip)`, GraphQL snapshot deterministic, никаких wall clock/RNG в schema/service. Evidence: `crates/strangecoin-indexer/src/schema.rs` unit (3), `crates/strangecoin-indexer/src/graphql.rs::graphql_query_output_is_a_deterministic_snapshot`, `tests/indexer.rs`.
- **Faucet wall-clock — изолирован в ops-слое**: UTC-день = `floor(injected_secs/86400)`, `try_consume_at` чистый; единственный `SystemTime::now()` — `src/faucet/mod.rs::system_clock()` (ops-обёртка, не consensus). Evidence: `src/faucet/rate_limit.rs` (4 unit), `docs/spec/faucet.md` §5.
- **Devnet/SDK**: `timestamp = height × 1s`, зашитый DEV-mnemonic (только chain_id 3), 100 блоков byte-identical; evidence — `tests/devnet_e2e.rs::devnet_mine_100_is_deterministic_and_height_based`.
- **Honesty**: недоступные данные — typed errors/`available=false`/`NotImplemented`, никогда фабрикация (`tests/agent_rpc.rs::agent_methods_contain_no_hardcoded_fixtures`, `crates/strangecoin-api/tests/explorer_rest.rs::write_methods_are_refused_and_cache_headers_are_honest`).

## 4. Residual Risks Stage 5+

Полный перечень — `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` (S4-VER-P01).
Ключевые строки: paymaster/AA + EIP-1559 (Stage 5), mobile UI, Go/Java/C++
SDK, ACP-over-gossip relay, ZK-ACP, MCP spec upgrade, WIT Component Model,
threshold encryption, peer-scoring weights/seed rotation/TOFU (Stage 4+/6),
TLA+ network (Stage 6), ops-gates + SCIP-0001 (mainnet freeze).

## 5. Tests + Coverage (S4-core P01..P08 / AI P05..P09 / S4-ui P01..P04 / S4-res P01..P04)

| Suite | Покрытие |
|-------|----------|
| `tests/rpc_{eth_read,send_raw,subscribe,rate_limit}.rs` (8+4+2+3) | V-53/V-54: golden reads, signing fail-closed, typed errors, token bucket/connections, WS subscriptions |
| `tests/agent_rpc.rs` (4) + `crates/strangecoin-api/tests/{method_tests,session_tests,auth_tests,integration}.rs` | V-53: live session/TTL, keyless fail-closed, no hardcoded fixtures, typed stubs |
| `tests/mcp_server.rs` (15) + `crates/strangecoin-mcp/tests/determinism.rs` (2) + fuzz `mcp_determinism` (11 arms, CI-only) | V-55/V-MCP-01/02: byte-identity, signed envelope, session auth, caps/pagination, bounded frames |
| `tests/acp_messages.rs` (8) + `tests/acp_settlement.rs` (3) + `tests/agent_acp_relay.rs` (2) + `tests/agents_three_party.rs` (2) | V-56/V-ACP-01: #24/#25 на direct+relay, real on-chain settlement, height timeout |
| `tests/indexer.rs` (3) + `crates/strangecoin-indexer/src/{schema,service,store,graphql}.rs` unit | V-58: idempotency, reorg Phase A/B, deterministic GraphQL, format guard |
| `tests/faucet.rs` (2) + `src/faucet/rate_limit.rs` (4 unit) | V-57: per-IP/per-address UTC-day quota, agent JSONL, mainnet fail-closed |
| `tests/{faucet_explorer_e2e,agent_console_e2e,docs_quickstart_smoke}.rs` | V-59: реальные данные в 3 SPA + docs smoke, моков нет |
| `tools/{explorer/web,agent-console,faucet/web}/` (vitest **21/27/16**, axe **6/5/2 — 0 critical**, i18n 2/2 каждого; portable Node 22.23.5, `--pool=threads --maxWorkers=1`) | V-59/V-60: UI-логика, i18n, a11y; CI jobs остаются авторитетными (`npm ci`/`npm audit`) |
| `tests/{devnet_e2e,sdk_e2e,cli_wallet,cli_subcommands}.rs`, `tests/metrics.rs`, `tests/legacy_leveldb_guard.rs`, `tests/snapshot_wire.rs`, `tests/stateless_vm_differential.rs` | Determinism/honesty, ops-packaging, wire snapshot/witness (V-48..V-52) |

Полный регресс (2026-12-08): `cargo test --workspace -j 2` — **160 suites /
1453 passed / 0 failed** (`EXITCODE=0`, `target/s4ver_workspace.log`; baseline
Stage 3 — 101/912), `cargo clippy --all-targets -- -D warnings` — exit 0
(0 warnings), web — explorer 21/21 + axe 6/6 (0 critical), agent console
27/27 + axe 5/5 (0 critical), faucet 16/16 + axe 2/2 (0 critical), fuzz-fallback
`canonical_decode_soak` 397,553 inputs / 0 panics за 10 s. cargo-fuzz
локально недоступен (Windows host, ASan/libFuzzer) — 15 target'ов в
`.github/workflows/nightly.yml`, CI-run неверифицируем с хоста. Детали —
`docs/stage4/INVARIANTS_ENFORCED.md` §Regression Audit Results.

---

**Related**: `docs/security/THREAT_MODEL.md` v4.0 · `docs/stage4/INVARIANTS_ENFORCED.md` · `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` · `docs/stage3/THREAT_MODEL_STAGE3.md` · `docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md` · `docs/ADR/0029-mcp-server.md` · `docs/ADR/0030-acp-agent-communication-protocol.md` · `docs/ADR/0031-professional-ui-replacement.md` · `docs/ADR/0036-web-ui-stack.md` · `analytics/prompt-stage4.md` S4-VER-P01
