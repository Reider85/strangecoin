# Stage 3 Residual Risks for Stage 4+ (S3-P14)

**Document**: `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`
**Status**: Complete ✅
**Date**: 2026-11-16
**Prompt**: S3-P14 (`analytics/prompt-stage3.md`)

Regression-перечень residual-рисков Stage 3 после закрытия S3-P01..S3-P13
(ADRs, storage crate + schema/backend, monolith-миграция + авто-миграция
LevelDB→RocksDB, индексы + perf/cache, witness wire codec, pruning
height-window, snapshot export/import). Не дублирует
`docs/stage3/INVARIANTS_ENFORCED.md` §Residual и
`docs/stage3/THREAT_MODEL_STAGE3.md` §4 — ссылается. Продолжает
`docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` (carry-over §3 ниже).

## 1. Stage 4+ attack surface (новые риски / отложенный wire-work)

| Risk | Описание | Fix path |
|------|----------|----------|
| Wire snapshot sync (GET_SNAPSHOT P2P) | ~~Stage 4+ residual~~ **Закрыт S4-res-P01**: Noise-XX + capability `Snapshot=0x10`, commitment-first, 4-step `verify_bytes`, отдельные bucket'ы, scoring за мусор; file-based путь сохранён как ops-альтернатива | ADR-0026 Amendment B, `crates/strangecoin-net/src/snapshot/`, `tests/snapshot_wire.rs`; новые векторы V-48/V-49/V-50 в THREAT_MODEL v3.5 |
| Wire witness integration (gossip/sync relay) | ~~Stage 4+ residual~~ **Закрыт S4-res-P02**: `GET_WITNESS`/`WITNESS` (`0x15/0x16`), capability `Witness=0x20` под `[sync] enabled`, канонический codec v1 без bump, stateless-верификация на приёме + `WitnessViolation` в ADR-0022 scoring; блоки с missing/forged witness теперь реально отклоняются на wire-пути | ADR-0024 Amendment D, `crates/strangecoin-net/src/{protocol/witness.rs,witness/}`, `src/witness_wire.rs`, `tests/stateless_light_client.rs` (4 wire-теста) |
| Stateless VM/contract-block verification (BF-S3-P03, variant B) | ~~Stage 4+ residual~~ **Закрыт S4-res-P03 (вариант A)**: `WITNESS_FORMAT_VERSION=2` несёт полные storage-sibling proofs + code preimage; `verify_block_stateless_with_vm` исполняет Create/Call на reconstructed partial state и пере-коммитит post `storage_root` в SMT. v1 remains read-only/fail-closed for contract blocks (`ContractBlockUnsupported` сохранён для v1-пиров) | ADR-0024 Amendment E, `crates/strangecoin-core/src/state/witness.rs`, `tests/stateless_vm_differential.rs`, `tests/stateless_light_client.rs`; V-51/V-52 в THREAT_MODEL v3.6. Post-mainnet bump — только SCIP |
| Snapshot freshness/rollback beyond формата | ~~Stage 4+ residual~~ **Закрыт S4-res-P01 для wire-пути**: `check_snapshot_header` сверяет высоту с максимумом `hello.height` snapshot-capable пиров (`[sync] max_age_blocks`), недостаток данных → full-replay. File-based mirror'ы остаются операционной ответственностью | V-50, `[sync] max_age_blocks`, `tests/snapshot_wire.rs::stale_snapshot_is_rejected`; split-brain-детект — monitoring |
| Witness decoder fuzzing | ~~Stage 4+ residual~~ **Закрыт S4-res-P02**: `fuzz_targets/state_witness_decode.rs` (round-trip property на успешном decode), 15-я цель в `nightly.yml`; coverage-прогон — CI-only, локально — stub-harness 8 входов / 0 паник | ADR-0024 Amendment D, `fuzz/README.md` (evidence table); CI-run локально неверифицируем |
| Deep-history witness build (BF-S3-P04) | Для `height <= tip − retention_blocks` full-node построителя нет дешёвого pre-state: каскад переходит на полный replay `chain[..height]` (O(height)); archival-нода продолжает пользоваться `state_history`-откатом. Verification-стоимость растёт с глубиной запроса, correctness сохраняется (root проверяется против родителя) | **Частично закрыт S4-res-P02**: опциональный content-addressed LRU (`[sync] witness_cache_capacity`, 0=off) снимает повторный replay для частых запросов; O(height) на cold-miss остаётся. Persistent SMT — SCIP-gated carry-over; wire-формат и консенсус не меняются |

## 2. Stage 3-specific residuals (storage layer)

| Risk | Описание | Fix path |
|------|----------|----------|
| Persistent SMT (trie-узлы в DB) | State root пересчитывается in-memory из state-записей; SMT-узлы не персистятся — каждый cold-open/rebuild платит recompute (performance, не correctness) | Residual ADR-0024 (§Alternatives); не Stage 3 (invariant #1 rebuild сохраняется); пересмотр — SCIP если станет consensus-relevant |
| Pruned `state_history` ограничивает deep re-org/replay-верификацию | Sweep удаляет исторические дельты старше window: глубокий re-org за пределами окна вынужден полным rebuild-from-chain; boundary #26 гарантирует, что current state/blocks целы | Осознанный trade-off ADR-0025 (retention_blocks default 5000 ≫ обычной глубины re-org); archival-режим — полный no-op; tuning — config, не SCIP |
| Snapshot withholding (операционный) | Wire-транспорт добавлен в S4-res-P01, но availability по-прежнему не гарантирован протоколом: при недоступности/withholding snapshot-пиров узел честно падает на полный replay | S4-res-P01 fallback + warn-log; Stage 4 ops: несколько независимых snapshot-пиров/зеркал (ADR-0026) |
| RocksDB C++ toolchain / platform drift | librocksdb-sys (bindgen, C++17) чувствителен к host toolchain; cross-сборка 3 платформ + CI-time bench ratio — не верифицируемы локально (Windows host) | Pin `rocksdb = "=0.25.0"` (SCIP-only update); CI matrix + release pipeline (S3-P15); «не верифицировано + причина» помечено в audit-секциях |
| One-shot миграция — dev-only reader | BF-S3-P01: `rusty-leveldb = "=4.0.0"` — только dev-deps (`tests/common/legacy_reader.rs` + пример `migrate-leveldb`), runtime-граф узла чист; авто-миграция заменена fail-closed проверкой | **Closed — S4-res-P04**: dev-dep + tooling example + reader + feature удалены; fail-closed проверка `.leveldb` осталась, операторы конвертируют через v3.0.x tooling до апгрейда |
| LRU cache invalidation surface | Точечный stale-read возможен при будущем коде, пишущем мимо `write_batch` (обход invalidate) | Контракт: все записи — через `Storage::write_batch`; state CF не кэшируется; code-review invariant (S3-P10) |

## 3. Carry-over SCIP-gated (consensus-changing, отложено)

| Risk | Stage | Комментарий |
|------|-------|-------------|
| Verkle/KZG замена SMT | Stage 3+ (SCIP; ADR-0006 amendment) | Stateless scaling; замена SMT — consensus-breaking; Stage 3 = witness-over-SMT (S3-P11) |
| State expiry (dormant accounts из current state) | Stage 3+ (SCIP; ADR-0025) | Stage 3 — только touch-tracking маркеры в `state_history` (данные для будущего SCIP); удаление current state требует wire-witness revival semantics |
| Receipts prune | Stage 3+ (SCIP) | Receipts — derived, не персистятся в Stage 3; prune появится только если receipts станут persisted (carry-over Stage 1.5/2) |
| Contract storage prune | Stage 3+ (SCIP) | Удаление контракта с storage не реализовано (carry-over Stage 1.5/2) |
| State rent / global state cap | Stage 3+ (SCIP) | Глобальный рост state не стягивается; per-contract 1MB cap не закрывает спам множеством контрактов (carry-over) |
| Erlay minisketch full impl (impl_id=1) | SCIP-gated (carry-over Stage 2) | Активная impl — documented stub (`impl_id=0`); minisketch-rs optional default-off (ADR-0021 escape hatch) |
| Fee market / constructor gas burning (инвариант #20) | Stage 5 (SCIP) | fee=0 → degenerate; EIP-1559-style dynamic base fee + burning split (carry-over) |

## 4. Carry-over non-SCIP (Stage 3+ / mainnet track)

| Risk | Stage | Комментарий |
|------|-------|-------------|
| Block-STM parallel execution | Stage 3+ | Serial execution; deterministic parallelISM design + differential testing serial-vs-parallel (carry-over Stage 2 §1; anti-goal Stage 3) |
| TLA+ формальная верификация network protocol | Stage 6 | `docs/spec/consensus.tla` покрывает только консенсус; Noise/gossip/Erlay не формализованы (carry-over Stage 2) |
| External audit | Stage 6 | Security audit track (carry-over Stage 1.5/2) |
| wasmi interpreter 0-days | continuous | Fuzz + differential wasmi vs wasmtime; K-framework — Stage 6 (carry-over Stage 1.5) |
| Контракт-level бизнес-логика | Stage 4+ (SDK, audits) | Sandbox не защищает от «легитимно злонамеренного» кода (carry-over) |
| SCIP-0001 (genesis key replacement) + ops-gates BUG-S1-013 (PGP-key offline keygen) / BUG-S1-015 (offline genesis key air-gapped keygen) | mainnet freeze | Human ops gates; НЕ блокируют Stage 3/4 (regtest/devnet scope); carry-over Stage 1.5/2 |
| Peer scoring weights / seed rotation / TOFU pinning | Stage 4+/6 | Network-операционные residuals (carry-over Stage 2 §2) |

## 5. Anti-goals Stage 4+ (cross-ref)

Полный anti-goal список — `analytics/prompt-stage3.md` §6 + AGENTS.md
§Key Constraints. Не дублируется; ключевые: SDK/devnet/indexer/JSON-RPC
faucet (Stage 4), Account Abstraction + EIP-1559 + threshold encryption
mempool (Stage 5), WIT ABI (Stage 4+), K-framework/ZK-VM/TLA+ network
(Stage 6+), BLS12-381 + bls_aggregate/PoS (Stage 7), metrics/Docker
(Stage 4 operations), multidimensional fees/PBS (Stage 5+/6+ research).

---

**Related**: `docs/stage3/INVARIANTS_ENFORCED.md` · `docs/stage3/THREAT_MODEL_STAGE3.md` · `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` · `docs/stage1.5/RESIDUAL_RISKS_STAGE2_PLUS.md` · `docs/security/THREAT_MODEL.md` v3.3 §7.1d · `analytics/prompt-stage3.md` S3-P14 · ADR-0024..0026
