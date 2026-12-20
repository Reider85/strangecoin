# AGENTS.md — Strangecoin Developer Guide

> **NOTE — Stage 3 complete (тег `v3.0.0-stage3`; S3-P01..S3-P15 done).** Этот файл ведётся инкрементально по правилу FBP10 из retro §8.1 (`prompt-stage2.md` §6.5, `prompt-stage3.md` §5): секции добавляются только в тех же коммитах, где уже существуют соответствующие артефакты (см. §Forbidden Updates). **Stage 2 — COMPLETE** (тег `v2.0.0-stage2`; артефакты S2-P01..S2-P24: ADR-0020..0023 + `crates/strangecoin-net/` + Noise/gossip/compact/Erlay/scoring/rate-limit + shadow + fuzz + интеграционные тесты + `docs/stage2/` + tag). **Stage 3 — COMPLETE** (тег `v3.0.0-stage3`; `analytics/prompt-stage3.md`, 15 промптов S3-P01..S3-P15, все закрыты; артефакты S3-P01..S3-P15: `docs/ADR/0024-storage-schema-and-engine.md` — storage schema + StorageEngine trait, аменда ADR-0008; S3-P02: `docs/ADR/0025-state-pruning-strategy.md` — state pruning (height-window, archival mode, SCIP-path); S3-P03: `docs/ADR/0026-snapshot-sync-format.md` — snapshot sync format (commitment-verified, file-based); S3-P04: `crates/strangecoin-storage/` — crate scaffolding + StorageEngine trait + pin rocksdb `=0.25.0` + vendor minisketch-rs; S3-P05: `schema.rs` — key codec (`KeyPrefix` index-subspace tags, BE key constructors, `SCHEMA_VERSION=1`, decoders); S3-P06: `rocks.rs` — RocksDbEngine (7 CF open, schema-version guard fail-closed, atomic WriteBatch, sorted prefix-iter, all-CF flush + subprocess crash smoke); S3-P07: monolith migration — `src/storage/` (Storage enum: RocksDB default + legacy leveldb transitional), per-block save (common-ancestor + diff vs snapshots), `state_history` pre-apply capture, mempool CF put/delete, `storage.path`/`storage.engine` wiring; S3-P08: `src/storage/migrations.rs` — one-shot LevelDB→RocksDB auto-migration (parse-all fail-closed → temp + atomic rename → legacy `.leveldb.bak`), `Storage` enum → single-backend struct, `engine` config-key + `LeveldbError` + `legacy.rs` удалены, `rusty-leveldb` → dev-only tooling (BF-S3-P01: reader в `tests/common/legacy_reader.rs` + пример `migrate-leveldb`); S3-P09: индексы O(1) — `txid→(height,index)`+raw, `hash→height`, `contract→storage_root` кэш в `save_state_engine` (Phase A reorg-deletes → Phase B puts → backfill legacy/мигрированных БД), facade `tx_location`/`get_tx`/`block_by_hash`/`chain_contains_*` через point-gets, `chain_has_tx` scan удалён (candidate-фильтр = HashSet, deviation), `tests/indices.rs`; S3-P10: perf — microbench ratio 719.7x local, crash-recovery suite, `CachedEngine` LRU, `block_cache_capacity`; S3-P11: stateless wire — canonical `StateWitness` codec (`WITNESS_FORMAT_VERSION=1`, sorted-by-address proofs, golden vector) + facade `build_witness_for_block`/`verify_incoming_block_with_witness` + e2e `tests/stateless_light_client.rs`; S3-P12: pruning — `crates/strangecoin-storage/src/pruning.rs` (height-window sweep `state_history` + archival no-op + expiry markers, `[pruning]`/`[node] mode` config, adopt-path trigger, `tests/pruning.rs`; S3-P13: snapshot sync — file-based export/import + 4-step commitment verify fail-closed (`crates/strangecoin-storage/src/snapshot.rs`, ADR-0026, `tests/snapshot_sync.rs`); S3-P14: verification — `docs/stage3/{INVARIANTS_ENFORCED (26/26), THREAT_MODEL_STAGE3 (V-43..V-47), RESIDUAL_RISKS_STAGE4_PLUS}.md` + `docs/security/THREAT_MODEL.md` → v3.3; S3-P15: closure — `docs/stage3/STAGE3_SUMMARY.md` (DoD 11/11) + Changelog 3.0.0 + версии root/core 3.0.0 + AGENTS Stage 3 sections + annotated tag `v3.0.0-stage3`). Секции §Active Stage, §Stage 3 Dependency Map, §Stage 3 Pin Policy, §Stage 3 Determinism Checklist **активны**; Stage 2 секции (§Stage 2 Dependency Map, §Stage 2 Pin Policy, §Stage 2 Determinism Checklist, §Stage 2 Pitfalls, §Stage 2 DoD, §Stage 2 Threat/Invariant Extensions) остаются как историческая справка.

## Project Overview

Strangecoin — Rust cryptocurrency (**v4.0.0**, edition 2021): PoW blockchain с secp256k1 подписями, blake3 хешированием, RocksDB хранилищем (Stage 4 complete, tag `v4.0.0-stage4`). **Stage 3 завершён** (`analytics/prompt-stage3.md`, 15 промптов S3-P01..S3-P15; exit gate — annotated tag `v3.0.0-stage3`; DoD 11/11 — `docs/stage3/STAGE3_SUMMARY.md`): storage crate `crates/strangecoin-storage/` (RocksDB, column families, schema versioning, индексы, batch/crash-recovery), stateless validation wire-witnesses, state pruning (EIP-4444 analog), snapshot sync; **Gate Stage 4/5 открыт**. **S3-P01..S3-P15 done**: ADR-0024 storage schema + ADR-0025 state pruning + ADR-0026 snapshot sync format + crate scaffolding `crates/strangecoin-storage/` + `schema.rs` key codec (KeyPrefix tags, BE key constructors, `SCHEMA_VERSION=1`) + `rocks.rs` RocksDbEngine (production backend) + monolith migration (`src/storage/` Storage enum, per-block incremental saves, mempool CF, `state_history`, config wiring) + one-shot LevelDB→RocksDB auto-migration (`src/storage/migrations.rs`: parse-all fail-closed, temp+atomic rename, legacy→`.leveldb.bak`; `Storage` enum → single struct; `storage.engine` key / `LeveldbError` / `legacy.rs` удалены; `rusty-leveldb` → dev-only reader (BF-S3-P01: `legacy-migrate` opt-in, пример `migrate-leveldb`, авто-миграции в узле нет)) + O(1) indices (`save_state_engine`: hash→height, txid→(height,index)+raw, contract storage-root кэш, reorg Phase A/B + legacy-backfill; facade `tx_location`/`get_tx`/`block_by_hash`/`chain_contains_*`; `tests/indices.rs`) + S3-P10 perf (microbench ratio 719.7x local, crash-recovery suite, `CachedEngine` LRU, `block_cache_capacity`) + S3-P11 stateless (canonical witness codec `WITNESS_FORMAT_VERSION=1` sorted-by-address + facade `build_witness_for_block`/`verify_incoming_block_with_witness` + light-client e2e `tests/stateless_light_client.rs`; wire в strangecoin-net — Stage 4+ residual) + S3-P12 pruning (`pruning.rs`: height-window `state_history` sweep + archival mode + expiry markers, `[pruning]`/`[node] mode` config + adopt-path trigger, `tests/pruning.rs`); S3-P13 snapshot export/import + commitment verify (`crates/strangecoin-storage/src/snapshot.rs`, `tests/snapshot_sync.rs`); S3-P14 invariants 26/26 + threat model v3.3 + residuals (`docs/stage3/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE3,RESIDUAL_RISKS_STAGE4_PLUS}.md`); S3-P15 DoD verification (`docs/stage3/STAGE3_SUMMARY.md`, Changelog 3.0.0, версии 3.0.0, tag `v3.0.0-stage3`). **Stage 1.5 завершён** (tag `v1.5.0-stage1.5` на origin → commit `1f133c7`, подтверждён через `git ls-remote --tags origin`): WASM smart contracts через `crates/strangecoin-vm-wasm` (wasmi `=2.0.0`, 13 host functions, 7 precompiles, JSON ABI, gas metering, reentrancy guard, limits, receipts/events, contract storage в SMT). **Stage 2 завершён** (`analytics/prompt-stage2.md`, 24 промпта S2-P01..S2-P24 закрыты, DoD 12/12 ✅ в `docs/stage2/STAGE2_SUMMARY.md`): production-grade P2P в `crates/strangecoin-net/` — Noise Protocol Framework (XX handshake + ChaCha20-Poly1305 + Ed25519 auth), gossip через INV, compact blocks BIP 152, Erlay reconciliation, peer discovery + DNSSEC + ADDR gossip, peer scoring + rate limiting, deprecated v0.8.6 messages cleanup, async migration network workers, shadow network tooling; exit gate — annotated tag `v2.0.0-stage2`. **Stage 1** завершён ранее (tag `v1.1.0-stage1`, `docs/stage1/STAGE1_SUMMARY.md`): pure core, Sparse Merkle state root, headers-first sync, EventBus, bech32, tokio, 5-component blockchain split. Stage 0 закрыт через debt prompts D01–D03 (`docs/stage0/STAGE0_SUMMARY.md`).

**Residual obligations остаются**: `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` (Stage 3+ deferred: RocksDB, Verkle, pruning, snapshot sync, Block-STM, Erlay full minisketch SCIP-gated, TLA+ network Stage 6) + `docs/stage1.5/STAGE1_5_SUMMARY.md` §4 (2 ops-gates для mainnet freeze: BUG-S1-013 PGP-key offline keygen, BUG-S1-015 offline genesis key air-gapped keygen — НЕ блокируют Stage 2/3/4, regtest/devnet scope; SCIP-0001 — единственный блокер mainnet, отдельный ops+code трек) и `docs/stage1/STAGE1_SUMMARY.md` §6. Stage 2 DoD закрыт — S2-P24 (`docs/stage2/STAGE2_SUMMARY.md`, tag `v2.0.0-stage2` — Gate для Stage 3 RocksDB и Stage 4 dev-experience). Stage 3 DoD закрыт — S3-P15 (`docs/stage3/STAGE3_SUMMARY.md`, tag `v3.0.0-stage3` — Gate Stage 4/5): закрыты Stage 3-элементы Stage-2-residuals (RocksDB/pruning/snapshot/witness), актуальный список Stage 4+ — `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` (S3-P14; `RESIDUAL_RISKS_STAGE3_PLUS.md` остаётся историческим для Stage 2).

**Key docs**: `analytics/prompt-stage0.md`, `analytics/prompt-stage1.md`, `analytics/prompt-stage1.5.md`, `analytics/prompt-stage2.md` (Stage 2 backlog, 24 промпта — все закрыты), **`analytics/prompt-stage3.md`** (Stage 3 backlog, 15 промптов S3-P01..S3-P15 — все закрыты), `analytics/ARCHITECT.md` (H1 «ARCHITECT3.md»), `analytics/ROADMAP.md` (этапный план, содержит «Этап 3»; файла `ROADMAP3.md` нет — de-facto Stage 3 backlog т.к. `analytics/BACKLOG3.md` не существует), `docs/ADR/`, **`docs/ADR/0024-storage-schema-and-engine.md`** (S3-P01 done — storage schema + StorageEngine trait, аменда ADR-0008), **`docs/ADR/0025-state-pruning-strategy.md`** (S3-P02 done — state pruning height-window + archival mode), **`docs/ADR/0026-snapshot-sync-format.md`** (S3-P03 done — snapshot sync format), **`docs/stage2/STAGE2_SUMMARY.md`** (Stage 2 DoD evidence, 12/12), **`docs/stage2/INVARIANTS_ENFORCED.md`** (22/22 Stage 2), **`docs/stage2/THREAT_MODEL_STAGE2.md`** (V-1/V-2/V-14/V-15/V-17/V-24), **`docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md`**, **`docs/stage3/STAGE3_SUMMARY.md`** (S3-P15 done — 11 DoD критериев + release), **`docs/stage3/TAG_RESOLUTION.md`** (BF-S3-P06 — решение B по target тега, список 37 коммитов, амнистия гейта §8.3 #1), **`docs/stage3/INVARIANTS_ENFORCED.md`** (S3-P14 — 26/26 Stage 3), **`docs/stage3/THREAT_MODEL_STAGE3.md`** (S3-P14 — V-43..V-47), **`docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`** (S3-P14), `docs/stage1.5/STAGE1_5_SUMMARY.md`, `docs/stage1.5/INVARIANTS_ENFORCED.md`, `docs/stage1.5/THREAT_MODEL_STAGE1_5.md`, `docs/stage1.5/RESIDUAL_RISKS_STAGE2_PLUS.md`, `docs/security/THREAT_MODEL.md` (v4.0 после S4-VER-P01: V-53..V-60; v3.6 — S4-res-P03 V-51/V-52; v3.5 — S4-res-P01 V-48..V-50; v3.4 — AI-P07, v3.3 — S3-P14), **`docs/stage4/STAGE4_SUMMARY.md`** (S4-VER-P02 — 20 DoD критериев + honesty + release), **`docs/stage4/INVARIANTS_ENFORCED.md`** (30/30), **`docs/stage4/THREAT_MODEL_STAGE4.md`**, **`docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md`**, `analytics/prompt-stage4.md` (23 промпта + 2 verification — все закрыты), `docs/spec/consensus.tla` (TLA+ baseline, 35,207 состояний PASS, 10 инвариантов incl. `ReceiptsRootMatch`).

---

## Active Stage: Stage 4 — COMPLETE (тег `v4.0.0-stage4`); следующий Stage 5 (Advanced features)

**Status (S4-VER-P02, 2026-12-09)**: Stage 4 закрыт — 23 промпта + S4-VER-P01/P02 done; DoD 20/20 (`docs/stage4/STAGE4_SUMMARY.md`), инварианты 30/30 (`docs/stage4/INVARIANTS_ENFORCED.md`), threat model v4.0 (`docs/security/THREAT_MODEL.md`), выпущен annotated tag `v4.0.0-stage4`. Honesty-гейты green; release-ассеты (6 бинарей + SHA256SUMS + cosign + SLSA) — CI-only, не верифицировано локально (нет `gh`/signing identity) — явный FBP, §6 `STAGE4_SUMMARY.md`. Версии: root/core `4.0.0`, net/storage/mcp/ui/api/indexer `0.2.0`, vm-wasm `0.3.0`, wallet/sdk/cli `0.1.0` (первый релиз). **Gate Stage 5+ открыт**; mainnet по-прежнему заблокирован SCIP-0001 + BUG-S1-013/015. Ниже — историческая хроника Stage 3/4.

**Status**: Stage 3 complete — S3-P01..S3-P15 закрыты, DoD 11/11 (`docs/stage3/STAGE3_SUMMARY.md`); exit gate annotated tag `v3.0.0-stage3` ставится S3-P15 («done» — только через тег, прецедент S2-P24). Precondition Stage 3 (тег `v2.0.0-stage2` → `346e3c0`) verified 2026-10-30. **BF-S3-P06 (вариант B)**: фактический target тега на origin — `23f4641` (ретаг 2026-11-19, исходный `89dd756`), локальный тег-объект `72015bc…` устарел; Stage 4 extension-коммиты в target амнистированы — `docs/stage3/TAG_RESOLUTION.md`.

**Stage 4 plan (history, now closed)**: `analytics/ROADMAP.md` «Этап 4 — Dev-experience + AI agents»; extension-трек AI-P01..AI-P05 / UI-P01..UI-P05 — `analytics/prompt-stage3.md` §8..§14. Extension closeout выполнен в UI-P05 (`[S4-UI-P05]`, ADR-0031 Amendment E): 5 экранов, strangler closeout, `Changelog.md` 4.0.0 (Unreleased). Закрытые extension-промпты: **AI-P01** (ADR-0028), **AI-P02** (ADR-0029 + `crates/strangecoin-mcp/`), **AI-P03** (ADR-0030 + ACP wire + EscrowVault), **AI-P04** (12 `agent_*` JSON-RPC методов в `crates/strangecoin-api/` — код закоммичен `a7a6c34`/`578d1e4`; `agent_getActivity` хардкод удалён S4-core-P07 (теперь `ActivityIndex`); **AI-P06 закрыт**: сервер заваен в узел как opt-in `AgentApiServer` `:9002` (`[rpc] agent_enabled`), 14 методов без fixture, height-based TTL в meta CF, signer-режимы `none`/`node_seed`, activity из indexer, e2e `tests/agent_rpc.rs`), **AI-P07 закрыт** (`[AI-P07]`, ADR-0029 Amendment 13, `docs/spec/mcp_server.md` v1.2): MCP hardening — cursor-пагинация `chain://block/{h}` и истории `subscribe_events` (`[mcp] max_page`, typed `-32030`), V-44 token bucket (`-32029`), живые EventBus-кадры ≤64 с bounded history + resub-hint, fail-closed session-авторизация `submit_tx` на обоих транспортах через `SessionAuthorizer` (root `src/mcp_authorizer.rs` поверх AI-P06), детерминизм-аудит и extended `mcp_determinism` (9→11 arms), threat model v3.4 `V-MCP-01/02`; mcp-cli остаётся env-gated (FBP в spec §9.1), **UI-P01** (ADR-0031), **UI-P02** (design system + 14 компонентов + a11y gate), **UI-P03** (wallet + `WalletBackend`), **UI-P04** (dashboard + tx detail), **UI-P05** (agent activity + settings + a11y audit + strangler closeout). **S4-core-P01** закрыт (`[S4-core-P01]`, `docs/spec/rpc_api.md`): production JSON-RPC 2.0 (`eth_*` + `sc_*`, HTTP+WS, `[rpc]` opt-in, `--headless`), 17 новых e2e-тестов + fuzz `jsonrpc_decode`. **S4-core-P02** закрыт (`[S4-core-P02]`, `crates/strangecoin-wallet/`, ADR-0028 Amendment A, `docs/SLIP44-registration.md`): BIP-39/44 HD-деривация (en + вендоренный ru-список), keystore import/export-xpub/change-password, CLI `wallet new|import|export-xpub|derive` + `--balance/--send --sign/--mine-once`, feature-gated Ledger (реальный HID-транспорт, CI — mock), e2e `--send --sign → eth_sendRawTransaction`. **S4-core-P03** закрыт (`[S4-core-P03]`, `crates/strangecoin-sdk/` + `crates/strangecoin-cli/`, `templates/contract/`, `docs/spec/sdk.md`): `cargo strangecoin new|test|deploy|verify|fuzz`, `RpcClient` (13 `eth_*`-read + 4 `sc_*` + WS), `Wallet`/`InMemorySigner`, `ContractFactory` (deploy/call/verify через `eth_getCode`+blake3), `contract_abi!`/codegen, `devnet_core` in-process (детерминированный DEV-mnemonic + инжектируемый timestamp; P04 закрыт 2026-12-02 — FBP-1); WAT-шаблон + честный `fuzz` (нет wasm32 target / cargo-fuzz — FBP-5). **S4-core-P04** закрыт (`[S4-core-P04]`, `src/cli/devnet.rs` + root `src/devnet_core.rs` + `tools/devnet/`, `docs/spec/devnet.md`): `sc devnet start|mine|fork` — изолированный regtest RPC-only process, 10 детерминированных DEVNET ONLY аккаунтов × 1000 SC, instant mining через `sc_devnetMine` (timestamp = height × 1s) и fork-from-snapshot с commitment-verify (только network_id 3, честный отказ от mainnet-fork); bin-алиас `sc`. **S4-core-P05** закрыт (`[S4-core-P05]`, `crates/strangecoin-api/src/explorer/`, `docs/spec/explorer_api.yaml` + `explorer_api.md`, `tools/explorer/backend/`): read-only REST (`/api/v1/{blocks,txs,addresses,contracts,events,search}`, opt-in `[explorer]` listener на 8547), O(1) search по индексам S3-P09, детерминированные пагинация/rate-limit, 405 на write; без S4-core-P07 адресный поиск — ограниченный скан, логи/расписки — tip-only (FBP в spec §6). **S4-core-P06** закрыт (`[S4-core-P06]`, `src/faucet/` + `tools/faucet/`, `docs/spec/faucet.md`): standalone `faucet` сервис (testnet/regtest only, mainnet fail-closed) с отдельным HD hot-wallet, `POST /fund`/`GET /status` на loopback, UTC-день 1 req/IP + 1 req/address в персистентном RocksDB, server-side captcha с честным dev-флагом, balance-floor alert и `faucet fund-agent --count N` (JSONL agent-keystores для AI-P05). **S4-core-P08** закрыт (`[S4-core-P08]`, `src/metrics/`, `src/metrics_otel.rs`, `docs/spec/metrics.md`, `tools/metrics/dashboard.json`): opt-in `[metrics]` (`enabled=false`, port 9595) Prometheus `/metrics` (peers/mempool/chain tip/block-time/gas/storage CF + cache/RPC/MCP/ACP latency), EventBus-driven счётчики, честные маркеры `faucet_available=0`/`tip_lag_available=0`/`indexer_available=0`, опциональный `metrics-otel` tracing-bridge с локальным экспортёром. Все **S4-core P01..P08 закрыты**; **AI-P05 закрыт** (`[AI-P05]`, ADR-0028 Amendment B: `crates/strangecoin-sdk` agent extensions, `sdk/typescript/`, `sdk/python/`, `cargo strangecoin agent devnet`, `tests/agents_three_party.rs`). **AI-P08 закрыт** (`[AI-P08]`, ADR-0030 Amendment A: `RealEscrowVault` — реальный on-chain settlement с receipt-check, персистентная ACP state machine в meta CF (`acp/lifecycle/` + `bytx/`), height-based auto-refund через новый `refund_timeout` selector, детерминированный relayer-сабключ из node seed, `sc devnet start --deploy-escrow`; `NoopEscrowVault` — только test/fuzz mock). **S4-ui-P01 закрыт** (`[S4-ui-P01]`, ADR-0036: `tools/explorer/web/` — SolidJS+Vite+TS SPA, 6 страниц поверх S4-core-P05, `assets/design/tokens.toml` → `tools/web-kit/tokens.css`, i18n 139 ключей × en/ru/zh, axe 0 critical, 21 тест, CI-джоба `web-ui`; FBP в `docs/spec/ui_web.md` §9). **S4-ui-P02 закрыт** (`[S4-ui-P02]`, `tools/agent-console/`, `docs/spec/agent_console.md`, ADR-0031 Amendment F + ADR-0024 Amendment C): 5 страниц (activity/ACP inspector/escrow monitor/playground/MCP catalogue) поверх реальных GraphQL/ACP-данных; shared `tools/web-kit/ts/` (explorer переведён без изменения snapshot'ов); indexer хранит декодированные ACP-envelope и проекции AI-P08 lifecycle (включая TIMEOUT после sweep), `INDEXER_FORMAT_VERSION=2`; e2e `tests/agent_console_e2e.rs` + записанный golden-фикстурный JSON; CI-джоба `agent-console-web`. **S4-ui-P03 закрыт** (`[S4-ui-P03]`, ADR-0036 Amendment B, `docs/spec/faucet_web.md` + `docs/spec/docs_site.md`): `tools/faucet/web/` — третий SPA на том же стеке (faucet REST, human-readable error codes, provider-agnostic captcha seam, txid + explorer link, en/ru/zh, axe 0 critical, 16 vitest), а `docs-site/` — детерминированный mdBook-генератор (ADR/SCIP-индексы, API reference, MCP catalogue, version banner, link/snippet gates); `pages.yml` = ОДИН Pages-деплой (docs в `/`, SPA в `/explorer/`, `/console/`, `/faucet/`), `ci.yml` — джоба `faucet-web` + e2e `tests/faucet_explorer_e2e.rs`/`tests/docs_quickstart_smoke.rs`. `S4-ui-P04` закрыт: единый source of truth `assets/design/tokens.toml` → CSS + `tokens_generated.rs` (egui), единый i18n-каталог `assets/design/i18n/*.ftl` + `key_map.toml`, сквозной AA-гейт на оба рендера, CI-джоб `design-system`; ADR-0031 Amendment G + ADR-0036 Amendment B, spec `ui_professional.md` v2.0. **S4-res-P01 закрыт** (коммит `[S4-res-P01]` создан): ADR-0026 Amendment B ДО кода; wire `GET_SNAPSHOT`/`SNAPSHOT_HEADER`/`SNAPSHOT_CHUNK` (`0x12..=0x14`, feature `strangecoin-net/snapshot`), capability `Snapshot=0x10` в HELLO, commitment-first + in-memory `verify_bytes`/`import_bytes`/`build_snapshot_bytes`, отдельные rate-buckets и `SnapshotViolation`, `[sync] enabled/snapshot_peers/max_age_blocks` + pre-start bootstrap с честным full-replay fallback, `tests/snapshot_wire.rs` (7), THREAT_MODEL v3.5 (V-48..V-50). **S4-res-P02 закрыт** (коммит `[S4-res-P02]` создан): ADR-0024 Amendment D ДО кода; wire `GET_WITNESS`/`WITNESS` (`0x15/0x16`), capability `Witness=0x20` под `[sync] enabled`, канонический codec v1 без bump, stateless-верификация на приёме + `WitnessViolation`, `NodeWitnessSource` + LRU (`[sync] witness_cache_capacity`), fuzz `state_witness_decode` (15-я цель `nightly.yml`, CI-run локально неверифицируем), `tests/stateless_light_client.rs` (+4 wire-теста). **S4-res-P03 закрыт** (`[S4-res-P03]`, ADR-0024 **Amendment E** до кода — буква «C» промпта занята UI-P02, «D» — S4-res-P02, FBP в BACKLOG): `WITNESS_FORMAT_VERSION=2` с полными storage-sibling proofs + code preimage (`blake3(code)==code_hash`), `verify_block_stateless_with_vm<V: VmExecutor>` (core 0 I/O, gas-bounded `BLOCK_GAS_LIMIT`), capability `WitnessV2=0x40` + теги `0x17/0x18` (HELLO/`MIN_PROTO_VERSION` не меняются), v1 decode read-only; differential `tests/stateless_vm_differential.rs`, e2e `tests/stateless_light_client.rs` (+3 v2-теста), Changelog 4.0.0 breaking note, THREAT_MODEL v3.6 V-51/V-52. Остаются residual/verification-треки S4-VER-P01/P02 (`S4-res-P04` закрыт: wallet-крейт, LevelDB-окно, Docker/systemd) (`analytics/BACKLOG.md`). Тег `v4.0.0-stage4` НЕ ставится до закрытия verification критериев (S4-VER-P01/P02, FBP10). Статусы — `analytics/BACKLOG.md`.

**Prompts done**: 15 / 15 Stage 3 (S3-P01..S3-P15); **23 / 23 Stage 4 + 2 / 2 verification** (S4-core-P01..P08, AI-P01..P09, UI-P01..P05, S4-ui-P01..P04, S4-res-P01..P04, S4-VER-P01..P02); **Stage 5: S5-core-P01..P07 done** (SCIP signaling / tail emission / EIP-1559 / sealed mempool / AA / paymaster / staking — P05: ADR-0041 + SCIP-0006 doc commit `b7f1021` **before** code, P06: ADR-0032 `62e8596` before code, P07: ADR-0042 + SCIP-0007 `c664406` before code — amendment-first gate §3 #2; UserOp codec v1, precompile `0x08`, isolated pool + `MempoolTrait`, opt-in bundler, live paymaster, `ValidatorDeposit` tag 5 + `FORMAT_VERSION` 11 + `stake/` ledger in SMT root, `pos_active:false` RPC; candidates #32/#33 + V-62/V-64 delta docs); **S5-mcp-P01 done** (ADR-0029 Amendment 15 doc commit `9d41887` **before** code — amendment-first gate §3 #2: 11 tools/7 resources, `estimate_fee` flat form + `{base_fee, suggested_tip, max_fee}` (legacy fields retained), `fee_history` (paginated, parity with `eth_feeHistory`), `get_userop_status`, read-only `paymaster_quote`, session-gated `submit_userop` (`-32002`), `chain://fees|userop|paymaster`; neutral `McpBackend` methods on `BlockchainFacade` + `[paymaster]` policy snapshot; catalog codegen single source + grep gate; N=3 determinism and fuzz corpus extended 11→17 arms; parity compares unit prices — FBP in ADR/spec); **S5-mcp-P02 done** (ADR-0029 Amendment 16 doc commit `853e93a` **before** code — amendment-first gate §3 #2: opt-in 2025-03-26 streamable HTTP at `/mcp/stream` (`[mcp] streamable_http`, default off) alongside unchanged stdio/legacy HTTP+SSE, protocol-version negotiation, resumable SSE (`id:`/`Last-Event-ID`) over bounded history, Ed25519 envelope + `SessionAuthorizer` fail-closed unchanged; `subscribe_events` gains `FeeDelta` / `UserOpLifecycle` (submitted→pooled→bundled→included/rejected from real admission/bundle/receipt seams) / `EscrowFeeContext` (MCP-only, indexer schema untouched), ≤64-event frames + resub-hint, spec v1.4; fuzz corpus 17→20 arms; FBP: no OAuth 2.1, spec text not fetched locally). Stage 5 tag `v5.0.0-stage5` — only after S5-VER-P01/P02 (FBP10).

**Track status** (см. §Stage 3 Dependency Map ниже):
- [x] ADRs track: S3-P01 (ADR-0024: storage schema + StorageEngine trait, аменда ADR-0008) — done
- [x] ADRs track: S3-P02 (ADR-0025: state pruning height-window + archival mode) — done
- [x] ADRs track: S3-P03 (ADR-0026: snapshot sync format) — done
- [x] Crate track: S3-P04 (scaffolding `crates/strangecoin-storage/` + workspace member + StorageEngine trait + pin rocksdb `=0.25.0`) — done
- [x] Crate track: S3-P05 (schema.rs: `KeyPrefix` index-subspace tags + per-CF key constructors + `SCHEMA_VERSION=1` + decoders) — done
- [x] Crate track: S3-P06 (RocksDbEngine: open 7 CF / WriteBatch / prefix-iter / schema guard; pin уже закрыт S3-P04) — done
- [x] Migration track: S3-P07 (monolith → strangecoin-storage: per-block keys, mempool CF put/delete, state_history pre-apply capture, config storage.path/engine wiring) — done
- [x] Migration track: S3-P08 (migrations.rs one-shot LevelDB→RocksDB: auto-run + `.leveldb.bak` rollback + fail-closed; leveldb engine/`engine`-key/`LeveldbError`/`legacy.rs` удалены; `rusty-leveldb` → optional `legacy-migrate`) — done; КГ-отклонение закрыто **BF-S3-P01**: reader перенесён в dev-deps (`tests/common/legacy_reader.rs` + пример `migrate-leveldb`), `legacy-migrate` выключен по умолчанию, `cargo tree --edges no-dev -i rusty-leveldb` пуст, авто-миграция в узле заменена fail-closed проверкой
- [x] Migration track: S3-P09 (indices: `txid→(height,index)`+raw, `hash→height`, `contract→storage_root` кэш; Phase A reorg-deletes → Phase B puts → backfill; facade `tx_location`/`get_tx`/`block_by_hash` точечными get'ами; `chain_has_tx` scan удалён) — done (deviations: address→balance индекс не создаётся — state CF уже O(1); candidate-мемпул-фильтр = one-shot HashSet — кандидат ещё не persisted; `SCHEMA_VERSION` остаётся 1 + backfill-on-save вместо bump)
- [x] Migration track: S3-P10 (batch microbench + crash-recovery suite + LRU block/tx cache) — done (deviations: test-based microbench вместо criterion — ratio **719.7x** локально (37.8s sequential×1000 put+flush vs 52.6ms один write_batch+flush), CI-time не верифицируемо; детерминированный kill-sweep `k∈{0,1,5,50}` вместо «random точки» (determinism checklist); engine-level `CachedEngine` вместо точечного facade-кэша — invalidate на write_batch покрывает reorg-удаления; `lru = "=0.19.0"`; `[storage] block_cache_capacity` default 4096, 0 = off)
- [x] Feature track: S3-P11 (stateless wire witnesses + light client e2e) — done (deviations: witness-over-SMT вместо Verkle — SCIP-gated ADR-0006; wire-интеграция в strangecoin-net — Stage 4+ residual; `state_history`-optimization для `build_witness_for_block` невыполнима — CF хранит только touched-дельты, а SMT-prove требует полный leaf-набор → replay `chain[..height]` как единственный путь, documented expensive; transfer-only baseline core-verify — Create/Call блоки stateless не верифицируются, pre-existing S1-P07; **BF-S3-P03**: fail-closed вариант B — `CoreError::ContractBlockUnsupported` до проверки witness, VM-путь (вариант A) — Stage 4+ residual)
- [x] Feature track (∥): S3-P12 (pruning height-window + archival) — done (deviations: expiry-marker lifecycle вместо literal «same window» age-out из ADR-0025 — last-touch value ≤ cutoff по построению, маркер умер бы в том же batch'е → create/refresh/remove-on-revival тем же sweep'ом, bounded 1/адрес; disk-smoke assert по count ключей, не bytes — compaction async (предписано промптом); `sweep → Result<PruneReport,_>` (sketch промпта без error-канала); stateless trigger `tip % sweep_every == 0` (идемпотентен, без persisted cursor); open-path save до `set_pruning` идёт с default-окном (≤1 sweep-cadence задержки, прецедент `set_allow_grant_blocks`); `PruneReport` расширен (`skipped`/`markers_*`); Light-режим сweeps как Full — ADR определяет только full/archival; literal `[node] mode` — top-level `node_mode` удалён + stale-warn в `Config::load`, прецедент `storage.engine` S3-P08)
- [x] Feature track (∥): S3-P13 (snapshot export/import + commitment verify + sync e2e `tests/snapshot_sync.rs`) — done
- [x] Verification track: S3-P14 (invariants 26/26 + threat model v3.3 + residuals Stage 4+; `docs/stage3/*`) — done
- [x] Verification track: S3-P15 (DoD 11/11 + Changelog 3.0.0 + версии 3.0.0 + tag `v3.0.0-stage3`) — done

**Exit gate**: annotated tag `v3.0.0-stage3` (S3-P15) — Gate Stage 4 (dev-experience) и Stage 5+. Storage — implementation detail (не consensus); Verkle/state-expiry/receipts-prune — SCIP-gated (ADR-0024/0025).

---

## Stage 3 Dependency Map

7 жёстких гейтов (`prompt-stage3.md` §3):

1. **Tag gate = Gate Stage 3**: ни один промпт S3-P01+ не начинается до подтверждения тега `v2.0.0-stage2`. ✅ Precondition verified 2026-10-30.
2. **ADR до кода**: S3-P04 не без S3-P01 (✅); S3-P12 не без S3-P02; S3-P13 не без S3-P03. ADR-0008 — superseded-in-part ADR-0024 (не перезаписывается).
3. **Crate scaffolding до schema/backend**: S3-P05 не без S3-P04; S3-P06 не без S3-P05.
4. **Backend до миграции**: S3-P07 не без S3-P06; S3-P08 не без S3-P07 (мигратор пишет в новую схему); S3-P09 не без S3-P08; S3-P10 не без S3-P09.
5. **Feature-track после storage core**: S3-P11/S3-P12/S3-P13 — после S3-P10, параллельны между собой.
6. **All proper до verification**: S3-P14 не без S3-P11..S3-P13; S3-P15 не без S3-P14.
7. **S3-P15 = Gate Stage 4/5**: Stage 4 (dev-experience) не начинается до тега `v3.0.0-stage3` (indexer/JSON-RPC требуют storage crate).

**Статус гейтов**: **1–7 ✅** — все промпты S3-P01..S3-P15 закрыты 2026-11-16; гейт 7 закрывается annotated-тегом `v3.0.0-stage3` (S3-P15).

Параллельные треки: (a) ADRs S3-P01..S3-P03 — parallel after tag gate; (b) Crate S3-P04 → S3-P05 → S3-P06 sequential; (c) Migration S3-P07 → S3-P08 → S3-P09 → S3-P10 sequential; (d) Feature S3-P11 ∥ S3-P12 ∥ S3-P13 после S3-P10; (e) Verification S3-P14 → S3-P15 strictly after all.

---

## Stage 3 Pin Policy

**Правило** (продолжение Stage 2 Pin Policy): crate-зависимости, затрагивающие data layout / consensus-adjacent persistence / криптографию, делятся на два класса:

1. **Точные пины `=`** (data layout / persistence / API-churn): обновление — только через SCIP + activation height после mainnet freeze.
2. **Caret-зависимости crypto/consensus** (семантика защищена не пином, а Dependabot ignore-правилами, GITHUB-P16): caret `"0.29"` = `>=0.29, <0.30` — patch-бампы внутри minor-линейки разрешены автоматически (обратно-совместимы, включая RUSTSEC), **minor/major-бампы — SCIP, не Dependabot** (`.github/dependabot.yml` `ignore` закрывает PR на `secp256k1 0.30+` и т.п. — регресс blind-merge `e464ba7` 2026-11-16, CI4 Промпт 1). Точный pin `=x.y.z` на этих крейтах НЕ ставится — он заблокировал бы security-patch.

| Crate | Pin | ADR | Промпт | Назначение |
|-------|-----|-----|---------|------------|
| `rocksdb` (rust-rocksdb) | **`=0.25.0`** — резолв 2026-10-30 в S3-P04 (зафиксирован здесь и в ADR-0024 §Decision) | ADR-0008 + ADR-0024 | S3-P04 | RocksDB storage engine (C++ via cc-rs; API churn между минорами; data layout) |
| `rusty-leveldb` | **удалён в S4-res-P04** (исторический pin `=4.0.0` — S3-P08/BF-S3-P01; строка оставлена как историческая справка) | ADR-0008 (закрытие окна миграции) | S3-P08, BF-S3-P01, S4-res-P04 | Read-only legacy LevelDB reader; dev-dep/тулинг/фича удалены, `cargo tree -i rusty-leveldb` пуст; конверсия — только v3.0.x tooling до апгрейда |
| `lru` | **`=0.19.0`** — резолв в S3-P10 (2026-11-14; MSRV 1.85) | ADR-0024 | S3-P10 | block/tx read cache (capacity-bounded `CachedEngine`, eviction order = read-path контракт) |
| `thiserror` (storage) | **`=2.0.21`** — зафиксирован 2026-11-30 из существующего Cargo.lock (BF-S3-P07, без upgrade; floor `2` в остальных крейтах не меняется) | ADR-0024 | BF-S3-P07 | Error enum convention в `strangecoin-storage`; storage-local exact pin замораживает workspace-резолв, bumps — SCIP |
| `tracing` (storage) | **`=0.1.41`** — зафиксирован 2026-11-30 из существующего Cargo.lock (BF-S3-P07, без upgrade) | ADR-0024 | BF-S3-P07 | Structured logging в storage-крейте (pruning sweep / snapshot), storage-local exact pin |
| `serde` (storage) | **`=1.0.229`** — зафиксирован 2026-11-30 из существующего Cargo.lock (BF-S3-P07, без upgrade) | ADR-0026 | BF-S3-P07 | Snapshot manifest types (optional JSON sidecar), НЕ hot-path encoding; storage-local exact pin |
| `blake3` (storage) | **`=1.8.7`** — зафиксирован 2026-11-30 из существующего Cargo.lock (BF-S3-P07, без upgrade); глобальная caret-строка `GITHUB-P16` ниже остаётся для root/core | ADR-0026 | BF-S3-P07 | Whole-file snapshot checksum (ADR-0026 trailer); storage-local exact pin замораживает workspace-резолв blake3 до SCIP |
| `hex` (storage) | **`=0.4.3`** — зафиксирован 2026-11-30 из существующего Cargo.lock (BF-S3-P07, без upgrade) | ADR-0026 | BF-S3-P07 | snapshot filename + `Block::hash` ↔ `[u8;32]` cross-check; storage-local exact pin |
| `secp256k1` | caret **`0.29`** — можно минор внутри 0.29.x; `>=0.30` — SCIP (dependabot ignore major+minor) | — | GITHUB-P16 | ECDSA подписи транзакций / ecrecover (consensus path; 0.30.0 удалил `secp256k1::rand` re-export + API recovery — сломал 4 файла при blind-merge `e464ba7`) |
| `secp256k1-sys` | transitive — не pin явно, версию решает `secp256k1` (dependabot ignore major+minor) | — | GITHUB-P16 | C++ binding rust-secp256k1 (cc-rs; идёт в комплекте с родителем) |
| `rand` | caret **`0.10`** — bump SCIP (dependabot ignore major+minor) | — | GITHUB-P16 | `OsRng` для keygen (wallet/node keystore, offline genesis key) |
| `rand_core` | caret **`0.10.1`** — пин `=` при mainnet freeze (dependabot ignore major) | — | GITHUB-P16 | RNG core traits (косвенно связан с rand-линейкой) |
| `aes-gcm` | caret **`0.10`** — bump SCIP (dependabot ignore major+minor) | — | GITHUB-P16 | Keystore encryption (PBKDF2+AES-GCM, `src/wallet.rs`) |
| `pbkdf2` | caret **`0.12.2`** — bump SCIP (dependabot ignore major+minor) | — | GITHUB-P16 | Keystore KDF (wallet password → key) |
| `blake3` | caret **`1`** — bump SCIP (dependabot ignore major); в `strangecoin-storage` — storage-local pin `=1.8.7` (BF-S3-P07) | — | GITHUB-P16 | Canonical serialization / PoW / SMT / txid хеширование (root/core); в storage — snapshot checksum |
| `base64` | caret **`0.22.1`** — bump SCIP | — | GITHUB-P16 | Legacy address codec (Stage 0→1 миграция БД) |

**Почему pin**: rust-rocksdb меняет API между минорами (0.21→0.22 CF-handle смена, 0.23 DefaultThreadMode) и сидит на data-layout пути (WAL/compaction semantics — crash-recovery инвариант S3-P10); C++ toolchain-поведение чувствительно к версии. После mainnet freeze любая смена = SCIP с activation height (синхронное обновление всех узлов обязательно — расхождение recovery-семантик = форк на restart). `rusty-leveldb` запинен в S3-P08 a posteriori: caret-бамп, меняющий семантику чтения legacy-блобов, = тихая порча one-shot миграции; деп умирающий, поэтому pin — постфактум-фиксация, не новый резолв. **BF-S3-P01**: деп переведён в `[dev-dependencies]` (reader + tooling example), pin `=4.0.0` сохранён — чтение legacy-блобов остаётся тем же. Crypto/consensus caret-зависимости (класс 2) защищены комбинацией caret-границы + Dependabot ignore (GITHUB-P16): `secp256k1 0.29→0.33` semver-formally minor для 0.x, Dependabot его не останавливает — останавливают ignore-правила; без них каждый blind-merge major-бампа повторяет инцидент CI4 §0.2 (CI красный → prerelease скипает dev-теги).

---

## Stage 3 Determinism Checklist

**V-21 extension для storage layer** (`prompt-stage3.md` §5): каждая новая storage-функция обязана быть детерминированной — одинаковый input → одинаковый output. Применяется к key-encoding (S3-P05), pruning sweep (S3-P12), snapshot export (S3-P13), witness codec (S3-P11).

1. **Нет `SystemTime::now()` / `Instant::now()` в encoding/pruning/snapshot-путях**. Триггеры (pruning sweep, snapshot cadence) — по block height, инжектируемому параметру (паттерн `tick_at` Stage 2).
2. **Нет `thread_rng()` / `OsRng` нигде в storage-крейте**. Checksums — blake3 (детерминированный).
3. **Key encoding — pure functions**: BE `u64` для heights/nonces; lexicographic order == numeric order; sorted `iterate_prefix` — deterministic order.
4. **Snapshot content детерминирован**: accounts/slots сортируются lexicographically перед записью; двойной экспорт одного состояния → byte-identical файл (кроме header timestamp, если добавится — вынести из body).
5. **`cargo test` воспроизводим**: round-trip/codec/pruning тесты не зависят от wall clock или порядка HashMap-итерации (sorted перед сравнением).

Ревью на детерминизм — обязательный пункт КГ S3-P05/S3-P11/S3-P12/S3-P13.

---

## Stage 3 DoD Quick Reference

11 критериев ROADMAP3 Этап 3 (`analytics/ROADMAP.md` §Definition of Done; ROADMAP-плана ADR-0020/0021/0022 → фактически ADR-0008+0024/0025/0026 — реnumbering-прецедент Stage 2). Финальная верификация — S3-P15 ✅ (2026-11-16, все 11/11, evidence в `docs/stage3/STAGE3_SUMMARY.md` §1).

| # | Критерий | Evidence (после закрытия) |
|---|----------|---------------------------|
| 1 | RocksDB миграция завершена, LevelDB удалён | monolith на `strangecoin-storage` (`src/storage/`, S3-P07); `storage.engine` key + leveldb engine удалены (S3-P08); `rusty-leveldb` — только dev-deps reader (BF-S3-P01: `legacy-migrate` opt-in, runtime-движок = RocksDB, `cargo tree --edges no-dev -i rusty-leveldb` пуст) |
| 2 | Stateless validation работает (light client верифицирует block без полного state) | `tests/stateless_light_client.rs` (S3-P11) + core `tests/witness.rs` |
| 3 | State pruning работает (disk usage уменьшается после N блоков) | `tests/pruning.rs` (S3-P12: window delete + disk-usage smoke keys-count) |
| 4 | Snapshot sync работает (new node без full chain download) | `tests/snapshot_sync.rs` (S3-P13: export/import restore + catch-up + 4 negative) |
| 5 | Indices работают (O(1) lookups) | `tests/indices.rs` (S3-P09: txid→height, hash→height, storage_root; address→balance = state CF point-get, deviation) |
| 6 | Performance: batch validation ≥10x быстрее sequential | `crates/strangecoin-storage/tests/write_batch_bench.rs` — ratio **719.7x** local (37.8s vs 52.6ms; CI-time не верифицируемо локально, прецедент FBP) |
| 7 | `crates/strangecoin-storage/` создан, storage перенесён | workspace member (S3-P04) + monolith wiring (S3-P07) |
| 8 | All Stage 0-2 invariants still enforced | `docs/stage3/INVARIANTS_ENFORCED.md` — 26/26 (22 baseline + #23..#26; S3-P14) |
| 9 | ADR «Why RocksDB instead of redb» написан | `docs/ADR/0008-rocksdb-plan.md` (Accepted) + аменда `docs/ADR/0024-storage-schema-and-engine.md` (S3-P01) |
| 10 | ADR «State pruning strategy» написан | `docs/ADR/0025-state-pruning-strategy.md` (S3-P02) + `docs/ADR/0026-snapshot-sync-format.md` (S3-P03) |
| 11 | `Changelog.md` обновлён: `3.0.0 — RocksDB + stateless + pruning` | секция `## 3.0.0 — RocksDB storage + stateless validation + pruning + snapshot sync` (S3-P15) + annotated tag `v3.0.0-stage3` |

---


## Stage 4 Pin Policy (AI/UI design + implementation track)

**Правила** (расширение Stage 2/3 Pin Policy): crate'ы, затрагивающие agent key management / SDK / UI, пинятся через `=`. Резолв конкретной версии — при land соответствующего промпта; обновление pinned версии — SCIP + activation height после mainnet freeze. Design-решения фиксируются в ADR до кода (FBP10).

| Crate | Pin | ADR | Промпт | Назначение |
|-------|-----|-----|--------|------------|
| `bip32` | **`=0.5.3`** (резолв S4-core-P02 2026-12-01; `default-features=false, features=["secp256k1","alloc"]`, k256-бэкенд) | ADR-0028 (Amendment A) | AI-P01 → S4-core-P02 | HD-деривация `m/44'/1234'/account'/change/index` + agent/session paths в `crates/strangecoin-wallet/`; FBP: версия резолвится в P02 (не AI-P05), т.к. S4-core-P04 зависит от HD |
| `bip39` | **`=2.2.2`** (резолв S4-core-P02) | ADR-0028 (Amendment A) | S4-core-P02 | BIP-39 12/24 слова en + seed derivation; ru — вендоренный Trezor-список (SHA-256 `6d2a9884…`), NFKD-нормализация |
| `sha2` (wallet) | **`=0.10.9`** | ADR-0028 (Amendment A) | S4-core-P02 | SHA-256 checksum BIP-39 для ru-списка + SHA256(agent_id) → u31 индекс |
| `unicode-normalization` | **`=0.1.26`** | ADR-0028 (Amendment A) | S4-core-P02 | NFKD-нормализация ввода для ru/mnemonic lookup |
| `ledger-transport` / `ledger-transport-hid` | **`=0.11.0`** (feature `ledger`, default-off) | ADR-0028 (Amendment A) | S4-core-P02 | APDU-подпись через HID; CI — mock-транспорт, на железе не верифицировано |
| `axum` | `=0.8.9` (резолв 2026-11-18) | ADR-0029 | AI-P02 | HTTP+SSE transport strangecoin-mcp (POST /mcp, SSE /mcp/events); upgrade требует ADR-0029 amendment |
| `serde_json` (mcp) | `=1.0.157` (security-бамп 1.0.154 → 1.0.157, RUSTSEC-2026-0649/0650, 2026-12-07; исходный резолв lock 2026-11-18) | ADR-0029 | AI-P02 | Canonical JSON для response signing (Value = BTreeMap, #23); pin во всех RPC/SDK/UI-крейтах (root — исторический caret `1.0.142`) |
| `futures-core` | `=0.3.34` (резолв lock) | ADR-0029 | AI-P02 | Stream-адаптер SSE-ответа (вручную impl поверх tokio mpsc — без tokio-stream) |
| `tower` (dev) | `=0.5.3` (резолв 2026-11-18) | ADR-0029 | AI-P02 | In-process HTTP tests (`ServiceExt::oneshot`) — без сокетов/reqwest |
| `http-body-util` (dev) | `=0.1.5` (резолв lock) | ADR-0029 | AI-P02 | Покадровое чтение SSE-стрима в тестах |
| `snow` (mcp) | **не listed напрямую** — наследуется `=0.10.2` через `strangecoin-net` | ADR-0029 | AI-P02 | Noise-XX идёт через net-API (отклонение: literal deps-лист ADR фиксирует в amendment 1) |
| `eframe` / `egui` | `=0.30.0` (eframe — фактический `=` в root Cargo.toml с `[UI-P02-A]`; egui транзитивен через eframe, лок в `Cargo.lock`; ранее `=0.22.0` — см. ADR-0031 Amendment A) | ADR-0031 (Amendment A) | UI-P01, CI4 Промпт 6 (`[UI-P02-A..C]`) | Render backend professional UI (`crates/strangecoin-ui/`); upgrade требует ADR-0031 amendment |
| `fluent` | `=0.16.1` (резолв 2026-11-26; `fluent-bundle`/`fluent-langneg` удалены из deps — неиспользуемые) | ADR-0031 (Amendment B) | UI-P02 | i18n локали en/ru/zh (`crates/strangecoin-ui/locales/`, 254 ключа каждая после UI-P05) |
| `unic-langid` | `=0.9.6` (резолв lock) | ADR-0031 (Amendment B) | UI-P02 | BCP-47 locale id для fluent (детерминированный парс `en`/`ru`/`zh`) |
| `toml` (ui) | `=1.1.8` (совпадает с root — `toml_edit 0.25` конфликтует через `toml_writer 1.2` с root `toml 1.1`) | ADR-0031 (Amendment B) | UI-P02 | Чтение/запись `[ui] theme` в config.toml (deviation: whole-file reserialization, комментарии не сохраняются) |
| `insta` (dev) | `=1.49.0` (резолв lock) | ADR-0031 (Amendment B) | UI-P02 | 28 детерминированных style-снапшотов 14 компонентов × light/dark (вместо headless render) |
| `axe-core` (vendored) | `4.9.1`, SHA-256 `182a40dc5d8207e626c09861ad65027d45e85e3a56d01045d068e2e88ee432ea` — opt-in `a11y-axe`, не hard gate | ADR-0031 (Amendment B) | UI-P02 | Advisory-аудит (`STRANGECOIN_AXE_AUDIT=1`, node+jsdom); hard gate — чистый Rust в `accessibility.rs` |
| `secp256k1` (в `strangecoin-net`) | caret **`0.29`** — та же линейка/политика, что root/core/crypto class 2 (без `=`: patch-бампы авто, minor/major — SCIP + Dependabot ignore) | ADR-0030 | AI-P03 | ACP agent-envelope подписи (optional dep фичи `acp`; пин-строка `secp256k1` Stage 3-таблицы покрывает линейку) |
| `tokio-tungstenite` (sdk) | `=0.29.0` (резолв из root dev-deps, S4-core-P01) | — | S4-core-P03 | WS-транспорт `RpcClient` (`eth_subscribe`), версия уже в Cargo.lock; hand-rolled HTTP без reqwest (FBP-2) |
| `futures-util` (sdk) | `=0.3.34` (резолв lock) | — | S4-core-P03 | Stream/Sink адаптер WS-подписок |
| `toml` (cli) | `=1.1.8` (совпадает с UI pin) | — | S4-core-P03 | `[networks.<name>]` в config.toml для `deploy`/`verify` |
| `rustls` (faucet) | **`=0.23.48`** (резолв BF-S4-P02; `default-features=false`, features `ring`/`std`/`tls12`/`logging`) | `docs/spec/faucet.md` | BF-S4-P02 | Прямой HTTPS `siteverify` (hCaptcha/Turnstile); ring — уже в графе через snow/hickory, второй C-бэкенд (aws-lc-rs) не тянется |
| `tokio-rustls` (faucet) | **`=0.26.6`** (резолв BF-S4-P02; Совместим с rustls `0.23.27+`) | `docs/spec/faucet.md` | BF-S4-P02 | `TlsConnector` для прямого captcha-верификатора |
| `webpki-roots` (faucet) | **`=0.26.11`** (резолв BF-S4-P02 на `=0.26.10`; [NIGHTLY-AUDIT-2026-12-10] бамп `0.26.10 → 0.26.11` — 0.26.10 в RUSTSEC-2026-0381 (distrusted emSign root), 0.26.11 — compat-shim, помеченный advisory как unaffected: он не несёт своего trust-store, а реэкспортирует корни из отдельного webpki-roots 1.x, резолвящегося в `1.0.12` (patched, `rustls-pki-types ^1.8` — совместим с rustls 0.23)) | `docs/spec/faucet.md` | BF-S4-P02 / NIGHTLY-AUDIT-2026-12-10 | Закреплённый набор Mozilla root CA (детерминированный TLS-траст без OS store) |
| `async-graphql` | `=7.0.17` (резолв S4-core-P07 2026-12-03; `default-features=false`) | ADR-0024 (Amendment B) | S4-core-P07 | GraphQL schema/subscriptions индекса (`crates/strangecoin-indexer/`); ручной апгрейд — только через ADR + SCIP после mainnet freeze |
| `async-graphql-axum` | `=7.0.17` (резолв S4-core-P07; требует axum `0.8.x`, совместим с pin `=0.8.9`) | ADR-0024 (Amendment B) | S4-core-P07 | axum-bridge для `/graphql` + `/graphql/ws` |
| `prometheus` | **`=0.14.0`** (резолв S4-core-P08 2026-12-03) | `docs/spec/metrics.md` | S4-core-P08 | `/metrics` exposition (text encoder); opt-in feature `metrics` |
| `opentelemetry` / `opentelemetry_sdk` | **`=0.31.0`** (резолв S4-core-P08; ниже latest из-за `tracing =0.1.41` exact pins в 5 крейтах — FBP-2 в spec) | `docs/spec/metrics.md` | S4-core-P08 | OTel API + SDKProvider (feature `metrics-otel`) |
| `tracing-opentelemetry` | **`=0.32.0`** (совместим с OTel 0.31 + `tracing-subscriber` 0.3.20; 0.32.1/0.33+ требуют subscriber ≥0.3.22 → `tracing ≥0.1.43`) | `docs/spec/metrics.md` | S4-core-P08 | `OpenTelemetryLayer` bridge |
| `tracing-subscriber` | **`=0.3.20`** (зафиксирован в S4-core-P08 ради совместимости с `tracing =0.1.41`; root исторически вы caret `"0.3"`) | `docs/spec/metrics.md` | S4-core-P08 | subscriber registry + fmt layer |
| `ts-rs` | **`=12.0.1`** (резолв AI-P05 2026-12-04; MSRV 1.78; dev-only codegen в `strangecoin-sdk` с фичей `ts`) | ADR-0028 (Amendment B) | AI-P05 | генерация TypeScript-типов из `agent_types.rs`; сгенерированные `.ts` закоммичены в `sdk/typescript/`, npm-установка не требует Rust toolchain; ignore в dependabot на major/minor/patch |
| Node.js / npm (web) | **22.23.5 / 10.9.9** (портативная установка; CI `actions/setup-node` pin `22.23.5`) | ADR-0036 | S4-ui-P01 | toolchain для `tools/explorer/web/`; winget-MSI требует UAC — используется portable zip во temp, системная установка НЕ выполнена |
| `solid-js` / `@solidjs/router` | **`=1.9.20` / `=0.15.4`** (резолв S4-ui-P01 2026-12-06; точные версии + `package-lock.json`) | ADR-0036 | S4-ui-P01 | UI-runtime и hash-роутинг SPA; router 2.x требует solid 2 + `@solidjs/web`, поэтому зафиксирован 0.15.x |
| `vite` / `vite-plugin-solid` / `vitest` / `typescript` / `@types/node` | **`=8.4.1` / `=2.11.17` / `=5.1.2` / `=5.9.2` / `=22.15.3`** (резолв S4-ui-P01) | ADR-0036 | S4-ui-P01 | сборка и тесты SPA; `npm ci`, `npm audit --audit-level=high` в CI |
| `axe-core` (web) | **`=4.9.1`** (та же версия/ SHA-256, что vendored в `crates/strangecoin-ui/vendor/axe.min.js`) | ADR-0036 | S4-ui-P01 | WCAG AA gate в jsdom (color-contrast отключён — нет layout; контраст проверяется `gen_tokens.py --check`) |
| `@noble/curves` / `@noble/hashes` (console) | **`=2.4.0` / `=2.4.0`** (резолв S4-ui-P02, `package-lock.json`) | ADR-0036 (Amendment A) | S4-ui-P02 | RFC 6979 secp256k1 challenge-подпись + blake3 bearer-токен в playground; апгрейд — только через ADR-аменду |
| `@playwright/test` (explorer, dev-only) | **`=1.66.0`** (резолв `npm view` 2026-12-11, `engines >=20`; `package-lock.json`) | ADR-0036 (Amendment C) | BF-S4-P06 | opt-in браузерный e2e-харнесс `STRANGECOIN_WEB_E2E=1` (`MODE=recorded|devnet`); браузерные бинарники не коммитятся, CI-джоба `web-e2e` gated `vars.WEB_E2E`; апгрейд — только через ADR-аменду |

**S4-ui-P03**: новых npm-пинов нет — `tools/faucet/web/` наследует точные версии S4-ui-P01 (Node 22.23.5, solid-js 1.9.20, router 0.15.4, Vite 8.4.1, Vitest 5.1.2, axe 4.9.1) с собственным закоммиченным `package-lock.json`; docs-site использует stdlib Python + уже закреплённый в `pages.yml` mdBook `0.4.52`.

Ожидаемые дополнения (не закреплены до land промптов): `snow` (Stage 2 carry, уже закреплён `=0.10.2`).

## Stage 4 Dependency Map (extension track)

Гейты (`prompt-stage3.md` §8.3, уточнено ADR-0031 Amendment E):

1. **Stage 3 gate**: код AI/UI — только после тега `v3.0.0-stage3` ✅. **BF-S3-P06 (амнистия, вариант B)**: ретаг 2026-11-19 включил в target `23f4641` коммиты UI-P01/UI-P02-A/B/C и AI-P02/AI-P03 — гейт #1 амнистирован задним числом (полный список 37 коммитов + обоснование — `docs/stage3/TAG_RESOLUTION.md`); повторных амнистий не будет, stage-тег иммутабелен.
2. **ADR до кода**: AI-P02/P03 — после ADR-0028/0029/0030; UI-P02..UI-P05 — после ADR-0031 ✅ (Amendments A–E).
3. **Pure-core boundary**: UI-крейт headless — никаких `strangecoin-core`/монолит-зависимостей; данные через backend-сеамы (`WalletBackend`, `DashboardBackend`, `TxDetailBackend`, `AgentActivityBackend`, `SettingsBackend`) и in-process адаптеры в `src/api/`.
4. **No consensus change**: extension не трогает consensus rules; paymaster/AA/fee market — Stage 5.
5. **`tests/two_clients.rs` green**: GUI-миграция не меняет headline-тест (он управляет `BlockchainFacade`, не GUI).
6. **WCAG AA gate**: `cargo test -p strangecoin-ui --features a11y-audit` — 5/5 экранов, light/dark; axe-core — opt-in advisory.
7. **AI-P05 gate**: Stage 5 paymaster full impl — после AI-P05 (stub допустим в Stage 4).

Гейты 1–7 закрыты (гейт 7 — AI-P05, `[AI-P05]`; Stage 5 paymaster full impl теперь разблокирован, stub допустим до Stage 5). Гейт 1 амнистирован для UI-P01/UI-P02-A/B/C + AI-P02/AI-P03 (прецедент: ретаг 2026-11-19, `docs/stage3/TAG_RESOLUTION.md`). Отклонения AI-P05 — ADR-0028 Amendment B: production settlement остаётся `NoopEscrowVault` до AI-P08 (e2e использует chain-backed test adapter), agent devnet = одна цепочка + N агентов (multi-node P2P — Stage 5+), npm-тест локально неверифицируем (нет Node.js). **Гейт AI-P08 закрыт 2026-12-05**: production settlement теперь `RealEscrowVault` (ADR-0030 Amendment A);历史 deviation из AI-P05 сохранён как запись, но более не описывает production-путь.

## Stage 4 Determinism Checklist

- Backend-seams и моки детерминированы: одинаковый input → одинаковый snapshot (unit-тесты в `backend.rs` и `src/api/mod.rs`).
- Нет `SystemTime::now()`/`thread_rng()` в hot-path экранов и адаптеров; timestamps берутся из `BlockHeader.timestamp`, mempool-строки — `timestamp=0`.
- Feed сортируется `(timestamp desc, id asc)`, peer-списки — по `node_id`, лимиты 64/16 — детерминированные константы.
- Runtime-действия оператора (ban/unban) — edge с `Instant::now()`, не consensus state; конфиг-тогглы MCP/ACP и seeds fail-closed с сообщением «config.toml + restart».
- Недоступные данные (indexer activity, ACP sessions, MCP clients, keystore isolation) помечаются `available=false`/`NotImplemented`, никогда не фабрикуются.
- **S4-core-P03 (SDK/devnet)**: `devnet_core` использует зашитый DEV-mnemonic (только chain_id 3) и `craft_block_at` с инжектируемым timestamp вместо `craft_block_with`/`now_secs()`; два прогона `cargo strangecoin test` дают byte-identical вывод. `fuzz` без cargo-fuzz возвращает exit 3 и явное сообщение, а не «успешный» прогон; wasm32-сборка шаблона документирована, но на хосте не верифицирована (FBP-5).
- **S4-core-P04 (local devnet)**: prefund-блок на высоте 1 и `sc_devnetMine` используют инжектируемый `timestamp = height × 1s`, без wall clock/RNG; два свежих devnet'а дают byte-identical хеши блоков (e2e + SDK). `devnet_enabled` ставится только CLI, не config; обычный узел отвечает `-32044`. `--automine` и mainnet/testnet-fork не реализованы и не фабрикуются (docs/spec/devnet.md §7).
- **AI-P05 (agent SDK)**: `AgentWallet` использует счётчик для session id (не clock/RNG); funding в agent devnet — скрафченный трансфер с `timestamp = height × 1s`; TS `canonicalJson` сортирует ключи; `canonical_json` Python сортирует ключи; ACP-подписи детерминированы (RFC 6979). Недоступные surfaces (`agent_*` живые с AI-P06 — недоступные режимы дают typed error; ACP relay до AI-P09, sponsor до Stage 5; production escrow жив с AI-P08) — typed errors, никогда фабрикация.
- **AI-P06 (live `agent_*`)**: TTL сессий/challenge — только block height через инжектируемый edge (production = tip facade, тест = подмена), персист в `meta` CF каноническим binary (BE heights); `session_id = blake3(pubkey|challenge|height)`, subkey — детерминированный HKDF из node seed; сетевой RNG/clock нет в encoding-путях. `agent_getActivity` сортирует `(height desc, id asc)`, без wall-clock полей. E2E (`tests/agent_rpc.rs`) использует инжектируемый timestamp/block height; `agent_sponsorTx` — typed `-32601`, indexer unavailable — typed `-32017`, keyless — `-32040`.
- **AI-P07 (MCP hardening)**: все tool/resource output — pure functions от chain state (`BlockHeader.timestamp` — consensus-поле, не wall clock); `SystemTime`/RNG отсутствуют в chain-derived output; clock входит только в rate-limit edge (`try_consume_at`, typed `-32029` при истощении), `Instant::now()` — только metrics-edge. Cursor-пагинация/`nextCursor` и height-keyed history детерминированы (N=3 byte-identical, fuzz `mcp_determinism` 11 arms); token bucket — чистый `try_consume_at(key, now_ms)` с инжектируемым clock; EventBus-кадры ≤64, dedup history по `(height, event)`, resub-hint несёт `fromHeight`, а не wall-clock. Write-tool auth fail-closed на stdio и HTTP (недоступные данные — typed error, никогда фабрикация).
- **AI-P08 (real settlement)**: `task_hash = blake3(canonical_json(task_spec))` — чистая функция; ключи `meta` CF — строки `acp/lifecycle/` + `acp/lifecycle/bytx/`, значения — versioned binary (BE heights, fixed-size id-поля), запись record+index одним атомарным batch'ом. Переходы — чистая таблица (`acp/lifecycle.rs`), недостижимые состояния дают typed error. Timeout — только по высоте: `sweep_timeouts_at(height, cadence)` срабатывает при `height % cadence == 0`, wall clock/RNG в encoding- и sweep-путях отсутствуют; `tokio::interval` — только wake-up триггер. Relayer-ключ — детерминированный `blake3(node_seed | "escrow_submitter_v1" | counter)`, агентские подписи остаются в calldata; `refund_timeout` не требует подписи агента (выплата только сохранённому `addr_a`, контракт перепроверяет `height > deadline`). Недоступные/contract-revert состояния — typed errors с компенсирующей записью, никогда «тихий success».
- **S4-res-P03 (witness v2)**: v2 codec — чистый байтовый вариант с сортировкой адресов и слотов, без `SystemTime`/RNG; gas-bound — чистая арифметика суммы объявленных `gas_limit` против `BLOCK_GAS_LIMIT` до VM-кадра; proof-пути фиксированы глубиной 256 и детерминированным `collect_siblings`. `verify_block_stateless_with_vm` не пишет в state cache и не использует wall clock; принудительный `Replay` для v2-построителя контрактных блоков исключает недетерминированный pre-state из windowed history (только аккаунты). v1 body decode read-only, v2 fail-closed на битых proof'ах.

## Stage 4 DoD Quick Reference (extension-часть)

| Критерий | Evidence | Статус |
|----------|----------|--------|
| 5 экранов professional UI + WCAG AA (#27) | `tests/screens/*_a11y.rs`, `tests/screens_a11y.rs`; `docs/spec/ui_professional.md` §7.4.1/§7.4.2 | ✅ UI-P05 + S4-ui-P04 |
| Единый дизайн-системный source (egui + web) | `assets/design/tokens.toml`, `tools/web-kit/gen_tokens.py`/`gen_i18n.py`/`check_token_duplicates.py`, `crates/strangecoin-ui/src/tokens_generated.rs`, `tests/{token_codegen,token_contrast}.rs`, `assets/design/i18n/`, CI `design-system`; ADR-0031 Amendment G + ADR-0036 Amendment B | ✅ S4-ui-P04 |
| MCP server (7 tools, 4 resources, stdio/HTTP+SSE) | `crates/strangecoin-mcp/`, `tests/mcp_server.rs` | ✅ AI-P02 |
| ACP wire + escrow + replay + real settlement | `crates/strangecoin-net/src/{protocol/acp.rs,acp/}`, `tests/acp_messages.rs`, `src/acp/settlement.rs`, `src/storage/acp_lifecycle.rs`, `tests/acp_settlement.rs`, ADR-0030 Amendment A | ✅ AI-P03 + AI-P08 |
| `agent_*` JSON-RPC surface (14 методов, live) | `crates/strangecoin-api/src/{methods,context,server}.rs`, `src/storage/agent_session.rs`, `src/blockchain/agent_backend.rs`, `tests/agent_rpc.rs`, `docs/spec/agent_integration.md` v1.2 | ✅ AI-P04 + AI-P06 (hardcoded-ветки удалены; session/batch/activity живые) |
| SDK Rust/TS/Python + devnet/faucet | `crates/strangecoin-sdk/` (`agent.rs`/`mcp_client.rs`/`acp_client.rs` + `sdk/typescript/`, `sdk/python/`), `crates/strangecoin-cli/src/agent_devnet.rs`, `tools/devnet/agent/`, `examples/agent_cookbook/`, `tests/agents_three_party.rs` (3 агента, 2 эскроу on-chain) + `tests/sdk_e2e.rs`, `src/cli/devnet.rs`, `src/faucet/` — S4-core P03/P04/P06 | ✅ AI-P05 (TS npm-тест — CI-only: нет Node.js на хосте; FBP в ADR-0028 B) |
| `eth_*` JSON-RPC (eth_* + sc_*, HTTP+WS) | `crates/strangecoin-api/src/{server,eth,sc,ws,rate_limit}.rs`, `tests/rpc_*.rs`, `docs/spec/rpc_api.md` | ✅ S4-core-P01 |
| HD wallet BIP-39/44 + ru wordlist + CLI + Ledger | `crates/strangecoin-wallet/`, `tests/cli_wallet.rs`, `docs/SLIP44-registration.md` | ✅ S4-core-P02 |
| indexer + explorer + metrics | `crates/strangecoin-api/src/explorer/`, `tests/explorer_{rest,openapi_sync}.rs`, `docs/spec/explorer_api.yaml` — explorer ✅ S4-core-P05; `crates/strangecoin-indexer/`, `tests/indexer.rs`, `docs/spec/indexer.md` — indexer ✅ S4-core-P07; `src/metrics/`, `src/metrics_otel.rs`, `tests/metrics.rs`, `docs/spec/metrics.md`, `tools/metrics/dashboard.json` — metrics ✅ S4-core-P08 | ✅ S4-core P05/P07/P08 |
| Web UI: explorer + agent console + faucet SPA + docs-site + landing | `tools/explorer/web/`, `tools/agent-console/`, `tools/faucet/web/`, `docs-site/` (+ `docs-site/landing/`, `check_landing.py`), `docs/spec/{ui_web,agent_console,faucet_web,docs_site}.md`, CI `web-ui`/`agent-console-web`/`faucet-web` + `pages.yml` (один Pages-деплой: landing `/`, docs `/docs/`, SPA `/explorer/`/`/console/`/`/faucet/`) | ✅ S4-ui-P01/P02/P03 + P04 + ADR-0036 Amendment D (design-system gates; Pages deploy — CI-only) |
| `Changelog.md` 4.0.0 + тег `v4.0.0-stage4` | `Changelog.md` (Released), `docs/stage4/STAGE4_SUMMARY.md` (DoD 20/20 + honesty audit), annotated tag `v4.0.0-stage4` | ✅ S4-VER-P02 (release assets — CI-only FBP) |

## Stage 2 Dependency Map

8 жёстких гейтов (`prompt-stage2.md` §1):

1. **Tag gate = Gate Stage 2**: ни один промпт S2-P01+ не начинается до подтверждения тега `v1.5.0-stage1.5` и закрытия всех S1.5-FBP01..FBP11. ✅ Precondition verified — см. §Active Stage.
2. **ADR до кода**: S2-P05 (crate scaffolding) не начинается без ADR-0020..0023 (S2-P01..S2-P04); S2-P07 (Noise handshake) не без ADR-0020; S2-P15 (Erlay) не без ADR-0021; S2-P17 (scoring) не без ADR-0022; S2-P16 (rate limiting) не без ADR-0023.
3. **Crate scaffolding до миграции**: S2-P06 не без S2-P05 (workspace member).
4. **Noise до peer management**: S2-P12 не без S2-P07..S2-P09 (peer connection требует encrypted transport).
5. **Peer management до gossip**: S2-P13 не без S2-P12 (gossip использует peer_manager для broadcast).
6. **Gossip до Erlay**: S2-P15 не без S2-P14 (Erlay reconciliation строится поверх compact-block-aware mempool).
7. **All proper до verification**: S2-P21 не без S2-P01..S2-P20; S2-P22 не без S2-P21; S2-P23 не без S2-P22; S2-P24 не без S2-P23.
8. **S2-P24 = Gate Stage 3/4**: Stage 3 и Stage 4 не начинаются до тега `v2.0.0-stage2`.

Параллельные треки: (a) ADRs S2-P01..S2-P04 — parallel after tag gate; (b) Crate S2-P05 → S2-P06 sequential; (c) Noise S2-P07 → S2-P08 → S2-P09 sequential; (d) Peer S2-P10 → S2-P11 → S2-P12 sequential; (e) Gossip S2-P13 → S2-P14 → S2-P15 sequential; (f) Limits S2-P16 ∥ S2-P17 parallel after peer; (g) Cleanup S2-P18 ∥ S2-P19 parallel after scaffolding; (h) Shadow S2-P20 parallel after scaffolding (optional); (i) Verification S2-P21 → S2-P22 → S2-P23 → S2-P24 strictly after all proper prompts; S2-P24 — gate for Stage 3/4.

---

## Stage 2 Pin Policy

**Правило**: все crate-зависимости, затрагивающие протокол / консенсус / криптографию / network transport, **pinned через `=`** (не `^`, не `*`, не patch-version range). Обновление pinned версии — только через SCIP + activation height **после** mainnet freeze. Аналогично существующему правилу для wasmi `=2.0.0` (ADR-0014/0015).

**Stage 2 pinned dependencies** (предстоящие, добавляются в `crates/strangecoin-net/Cargo.toml` по мере выполнения промптов):

| Crate | Pin | ADR | Промпт | Назначение |
|-------|-----|-----|---------|------------|
| `snow` | `=0.10.2` | ADR-0020 | S2-P07 | Noise Protocol Framework (XX handshake, ChaCha20-Poly1305 transport) |
| `ed25519-dalek` | `=2.0` (резолвится в 2.0.0; lock унифицирован со `strangecoin-vm-wasm`, req `"2"`) | ADR-0020 | S2-P09 | Ed25519 internal P2P identity (node_id auth) |
| `hkdf` | `=0.12.1` | ADR-0020 | S2-P09 | HKDF-SHA256 для детерминированного вывода Noise ephemeral keys (чек-лист #3) |
| `sha2` | `=0.10.9` | ADR-0020 | S2-P09 | Sha256 для `hkdf` (на handshake key-derivation path) |
| `minisketch-rs` | `=0.1.9` (optional, default-off; активная impl — documented stub, см. Статус S2-P15) | ADR-0021 | S2-P15 | Erlay reconciliation (PinSketch sketches, mincut protocol) |
| `siphasher` | `=1.0.4` | — | S2-P14 | Compact blocks BIP 152 (siphash short tx IDs) |
| `hickory-resolver` | `=0.26.3` (features `dnssec-ring`, дефолтные `system-config`/`tokio`) | — | S2-P11 | DNSSEC validation для peer discovery |
| `chacha20poly1305` | через `snow` (не напрямую) | ADR-0020 | S2-P08 | AEAD transport encryption |

**Почему pin**: Noise API может меняться между majors (snow 0.9 → 0.10 breaking); minisketch-rs C++ bindings чувствительны к версии cc-rs; ed25519-dalek 2.0 имеет breaking API vs 1.x; hkdf/sha2 сидят на handshake key-derivation path (детерминизм S2-P09); hickory-resolver ломает API между минорами (0.24 → 0.26 удалил `TokioAsyncResolver`/`ResolveError`, ввёл `TokioRuntimeProvider`/`NetError`) и сидит на trust-пути DNSSEC-валидации seed'ов (V-16). После mainnet freeze любая смена pinned version = SCIP с activation height, чтобы все узлы обновились синхронно.

---

## Stage 2 Determinism Checklist

**Критический инвариант V-21 extension для network layer** (`prompt-stage2.md` §0 строки 129–133, §6.7 строка 1621): каждая новая network-функция обязана быть детерминированной — одинаковый input → одинаковый output. Ephemeral keys генерируются на старте узла из long-term seed (keystore), **НЕ** из system RNG в момент handshake.

5-пунктовый чек-лист применяется к каждой новой network-функции (S2-P07 Noise handshake, S2-P08 transport, S2-P15 Erlay sketches, S2-P17 peer scoring):

1. **Нет `SystemTime::now()` / `Instant::now()` в hot-path**. Таймстампы берутся из `BlockHeader.timestamp` (consensus layer), не из системных часов. Для TTL-логики (ban expiry, peer scoring decay) — только block height.
2. **Нет `thread_rng()` / `OsRng` в handshake/sketch/scoring**. Все keys/sketches/salt — из `keystore.long_term_seed` через HKDF derivation. `OsRng` разрешён только для one-time keypair generation на старте узла (offline, до запуска network).
3. **Ephemeral keys из long-term seed**: Noise ephemeral keypair — HKDF(seed=long_term_node_seed, info=b"noise_ephemeral_v1", counter=node_start_counter). Это обеспечивает forward secrecy (ephemeral keys перегенерируются на каждом старте) + reproducibility (один и тот же seed → та же последовательность ephemeral keys).
4. **Сортировка peer lists по детерминированному ключу** (node_id lexicographic), **не** по времени получения. Если два узла получили peer list в разном порядке — итоговый отсортированный список должен совпадать.
5. **`cargo test --features deterministic_replay` round-trips identically across runs** (используется fixed-seed RNG в tests). Если новая функция ломает deterministic_replay тест — она не детерминирована.

Ревью каждой новой network-функции на детерминизм — **обязательный пункт КГ** в каждом из S2-P07/P08/P09/P15/P17 (см. `prompt-stage2.md` §0 строка 132).

**Статус S2-P07 (2026-10-26) — deferred obligation по пунктам 2–3 закрыт в S2-P09**: сигнатура `NoiseHandshake::initiator/responder(static_key)` была зафиксирована спекой промпта S2-P07, поэтому эфемерный X25519-ключ шёл из snow default resolver (OS CSPRNG) — чек-лист это запрещает. Решение принято явно при выполнении S2-P07 и зафиксировано в commit message (правило «отклонения — явно»). Закрыто вместе с keystore-интеграцией (`NodeKeypair::from_keystore` + `wallet::load_or_create_node_keypair`): HKDF(seed=`keystore.long_term_seed`, `info=b"noise_ephemeral_v1" || counter`) → собственный `snow::resolvers::CryptoResolver` (`noise/ephemeral.rs`) вместо default. Пункты 1/4/5 S2-P07 не затронуты (нет time- и peer-list-логики).

**Статус S2-P08 (2026-10-26)**: obligation пунктов 2–3 не закрыт на момент S2-P08 (тот же дефолтный resolver) — закрыт в S2-P09 (см. статус выше); сами transport-функции чек-лист не нарушают: нет time/RNG/I/O, nonce-счётчики стартуют с 0 и двигаются ровно на 1 за кадр, ключи — из handshake transcript. Rekey-расписание (N сообщений / M байт, синхронизируемое между пирами, noise rev1 §11.3) — примитив `NoiseTransport::rekey()` готов, триггер придёт с connection loop (S2-P12/S2-P19).

**Статус S2-P09 (2026-10-26) — obligation пунктов 2–3 закрыт**: эфемерные ключи Noise больше не берут OS CSPRNG — `SeedResolver` (`noise/ephemeral.rs`) подменяет только RNG snow's resolver (DH/hash/cipher — default), seed = `HKDF-SHA256(long_term_seed, info = b"noise_ephemeral_v1" || counter_be)`, стрим — blake3 в counter mode. Счётчик живёт в `Arc`-внутренности `NodeKeypair` (fetch_add на каждый handshake): одинаковый seed + тот же порядок handshakes → та же последовательность ephemeral keys (reproducibility), каждый следующий handshake → новый ключ (forward secrecy в пределах прогона узла). `OsRng` — только при однократном создании `keystore/node/node_key.json` на старте (разрешено чек-листом). Тест: `tests/noise_auth.rs::ephemeral_keys_are_reproducible_per_seed_and_fresh_per_handshake` + unit-тесты `noise/ephemeral.rs`. Trade-off (зафиксирован явно): эфемер выводится из long-term seed, поэтому компрометация seed раскрывает записанные сессии этого узла — принято ради reproducibility (§0 требует «один и тот же seed → та же последовательность»); верификация — S2-P23/S2-P24. Обязательный пункт КГ-ревью на детерминизм выполнен (нет time/RNG/I/O в handshake-пути, счётчики + transcript-only ключи).

**Статус S2-P11 (2026-10-26)**: чек-лист не обязателен для S2-P11 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно. Пункт 4 выполняется: `bootstrap` дедуплицирует и сортирует кандидатов по `(addr, node_id)`, `AddrBook::top_k_sorted` / `broadcast_known_addrs` — по `node_id` (NodeId получил `Ord`); повторный прогон с теми же входами → тот же упорядоченный список (`bootstrap_merges_gossip_and_seeds_deterministically`). RNG нет нигде (включая ADDR-рассылку — вместо «случайным пирам» из спеки детерминированный round-robin по отсортированным recipients, отклонение зафиксировано в коммите); `Instant`/`SystemTime` на discovery-путях нет (бюджет 30s — параметр, `tokio::time::timeout` + симулированный clock в тестах). Осознанное ограничение: список жёстких seed-адресов не ротируется автоматически (rotation of seeds из V-16) — ручная ротация через `network.json`, автоматическая отложена до S2-P12/S2-P17 (peer store с TTL).

**Статус S2-P12 (2026-10-26)**: чек-лист не обязателен для S2-P12 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно. Пункты 1/2 выполняются: scoring — чистая функция счётчиков (`PeerStore::update_score`, скелет), нет `SystemTime`/`Instant`/RNG на scoring-путях; wall clock только на edges (сравнение `ban_until < now` в `tick_at` + age/remaining-stamps при load/save `network.json` — ban policy, не consensus state). Тесты инжекят часы (`tick_at(t0 + 3601s)` вместо сна). Пункт 4: итерации (broadcast, tick, persist, `known_addr_entries`) сортированы по `node_id` — одинаковый набор → одинаковый порядок. Noise static X25519 для dial выводится детерминированно (`HKDF(seed, info=b"noise_static_v1")`, `noise/ephemeral.rs`), без OS CSPRNG; `connect_to_peer` без RNG. Осознанный scope: read-loop входящих сообщений и backpressure (`try_write` WouldBlock) отложены на S2-P19 — детерминизм не затронут.

**Статус S2-P13 (2026-10-26)**: чек-лист не обязателен для S2-P13 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно. Пункты 1/2/3 выполняются: кодеки (`gossip/{inv,get_data}.rs`, `GossipMessage`) — чистый byte-shuffling, нет `SystemTime`/`Instant`/`RNG`/I/O; `GossipState` — `HashMap<NodeId, HashSet<InventoryItem>>` без clock/RNG (cap 4096/peer, clear-on-overflow — паттерн `SEEN_CAP`); `announce_*`/`handle_*` не таймстампятся. Пункт 4: `announce_*` итерирует `PeerManager::connected_peers()` (sorted by `node_id` из `ConnectionPool::node_ids_sorted`) — детерминированный порядок отправки. Осознанный scope: txid-lookup покрывает только mempool (`chain_contains_tx` требует полной tx — lookup по mined-txid отсутствует, задокументировано в `broadcast.rs`); межпроцессная доставка (read-loop) — S2-P19.

**Статус S2-P14 (2026-10-27)**: чек-лист не обязателен для S2-P14 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно. Пункты 1/2/3 выполняются: кодеки (`gossip/compact_blocks.rs`) + `short_id` — чистые функции без `SystemTime`/`Instant`/`RNG`/I/O; compact-block nonce **детерминированно** выводится из block hash (`derive_nonce`, отклонение от random-nonce BIP 152 зафиксировано в module docs — диктуется пунктом 2); `fill_up`/`apply_block_txn` не таймстампятся, мемпул-резолв итерирует `mempool_txs()` (порядок не влияет на результат — сверка через merkle `tx_root`). Пункт 5: codec round-trip + fill-up тесты воспроизводимы между прогонами (нет RNG). Осознанный scope: отправка compact-block через live connection loop и per-peer capability gating — S2-P19 (connection loop ещё не читает входящие сообщения).

**Статус S2-P15 (2026-10-27)**: чек-лист **обязателен** для S2-P15 (в списке §0). Пункты 1/2/3 выполняются: `mincut.rs` (`create_sketch`/`decode_difference`/`short_id`) — чистые функции (сортировка + two-pointer XOR + byte encoding), без `SystemTime`/`Instant`/RNG/I/O; элементы валидируются строго-возрастающими при parse (тот же input → тот же output на обеих сторонах); TxId→element = truncation first-8-bytes blake3 (fixed, salt-free encoding, ADR-0021), zero-element исключён (fallback на INV-announce path). `reconcile_at` читает `Instant` только для stamp триггера (edge, паттерн `tick_at`), скетчи и decode остаются pure; resolved TxId-списки сортируются lexicographically перед передачей (ADR-0021 #3), fallback-inventory сортируется по txid (checklist #4). Пункт 5: `deterministic_replay` — feature в workspace отсутствует (doc-only ссылка), воспроизводимость покрыта byte-identical sketch + identical decode тестами (`cargo test -p strangecoin-net` 64 lib + 5 erlay). **Отклонения от literal спеки (FBP, зафиксированы в `erlay/mod.rs` + коммите)**: (a) `minisketch-rs =0.1.9` optional default-off (bindgen 0.49 требует libclang, на хосте нет — verified 2026-10-27), активная impl = documented capacity-bounded stub (ADR-0021 escape hatch, `impl_id=0`; `impl_id=1` зарезервирован за SCIP-gated PinSketch); (b) дефолты триггера 60s/1000 (ADR-0021) вместо 5s/5000 промпта — ADR принят позже и supersede; (c) `decode_difference` возвращает `Vec<u64>` short ids, не `Vec<TxId>` (32-byte TxId неинвертируем из GF(2^64); каждая сторона резолвит только свою половину diff — `reconcile` возвращает `Vec<TxId>` per prompt); (d) `fallback_full_relay`: +`peer`/`+GossipState`, `mempool: &Mempool` → `&dyn BlockchainView` (прецедент broadcast.rs), chunked INV по `MAX_INV_BATCH`. Осознанный scope: wire-carriage sketch envelope и capability-gating раундов — S2-P19 (connection loop); config.toml surface для `ReconciliationConfig` — с живой wiring.

**Статус S2-P16 (2026-10-28)**: чек-лист **не обязателен** для S2-P16 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно по ADR-0023 §Determinism. Пункты 1/2 выполняются: refill — чистая арифметика `(bucket state, injected now)`, без `SystemTime`/RNG/фоновых таймеров; clock входит только через `_at` API edge (паттерн `tick_at`/`reconcile_at`), тесты гоняют симулированный clock (0 sleep в тестах `rate_limiter.rs` и `tests/rate_limit.rs`). Пункт 3 не применим (нет ephemeral keys). Пункт 4: peer-списки не сортируются в лимитере (state = per-addr HashMap, порядок не влияет на вердикты). **Отклонения от literal спеки (FBP, зафиксированы в module docs + коммите)**: (a) `PeerRateLimiter` +`banned_until`/`ban_duration` — ADR-0023 «ban 5 min» не выражается через `ban_threshold`/`ban_window` из скетча; (b) отдельные legacy sync-бакеты `get_headers`/`get_blocks` (ADR bucket table) — у 10-variant `MessageType` промпта нет sync-вариантов; +`rate_limit_ban_duration_sec` и `get_headers`/`get_blocks` в `rate_limit_per_type` — сверх списка ключей промпта, но требует ADR-0023 «Tuning surface»; (c) clock-injected `_at` варианты — literal сигнатуры промпта (`try_consume(&mut self, count)`) оставлены как wrappers; (d) burst-тест: буквальный КГ «200 INV OK» противоречит INV=100 burst (ADR-0023 worked example) — main-bucket burst тестируется через тип без саб-бакета (`Hello`), INV cap отдельно 100/101; `create_node_for_test` получает тест-конфиг main=100/10 (Stage-1 эквивалент), чтобы существующий `tests/rate_limit.rs` (флуд 200) банится без правок; (e) `handle_connection`: `Exceeded` → drop message + continue, `Ban` → close (ADR fail-closed «refused, dropped» + накопление violations на одной связи; старое поведение закрывало на первом Exceeded); (f) `apply_rate_verdict(Ban)` → `record_rate_violation` **+** `ban_peer(..., persistent=true)` — persistent-флаг в S2-P12 = «записан на диск», `until` остаётся temp 5 min (КГ «ban state persists in network.json» невыполним иначе при ADR-0022 «temp не пишется»); production-wiring `check_rate` для gossip-типов и `apply_rate_verdict` — S2-P19 (inbound loop, node_id известен после Noise auth), как и seam `record_rate_violation` в S2-P12.

**Статус S2-P17 (2026-10-28)**: чек-лист **обязателен** для S2-P17 (в списке §0). Пункты 1/2 выполняются: `compute_score`/`decide` — чистые функции факторов+конфига (нет `SystemTime`/`Instant`/RNG/I/O); счётчики/EWMA обновляются только от protocol-событий (одинаковая последовательность → одинаковый score); wall clock входит только через edge — инжектируемый `now` в `update_score` (штампует `until`) и сравнение `ban_until < now` в `tick_at` (ban policy, не consensus state). Пункт 3 не применим (нет ephemeral keys). Пункт 4: `tick_at` итерирует `peer_ids_sorted` — порядок не влияет на результат (score зависит только от собственного record). Пункт 5: feature `deterministic_replay` отсутствует (doc-only ссылка, как в S2-P15); воспроизводимость — pure-formula unit-тесты + injected-clock (`cargo test -p strangecoin-net` 74 lib + 7 peer_scoring, verified локально). **Отклонения от literal спеки (FBP, зафиксированы в module docs + коммите)**: (a) `update_score(record, config, now)` — скетч без `now` не может вычислить `until` для BanDecision (паттерн `tick_at`); (b) `ScoringConfig` +`invalid_full_weight`/`violation_full_weight` — ADR-0022 tuning surface, отсутствуют в скете промпта; (c) uptime = responsive fraction `responsive/observed` (ADR-0022 deviation #4) вместо cumulative `uptime_seconds / MAX_UPTIME_SEC` — поле `uptime_seconds` сохранено как числитель (wire-compat), +`observed_seconds` (`serde(default)` для старых файлов), anchor/flag — in-memory; (d) формула — ADR-0022 (counters вычитаются, quality нормируется на grading-weight max, norms без upper clamp) вместо аддитивного literal скетча (аддитивный вариант инвертирует «score < threshold → ban»); (e) `decide` несёт `SCORE_EPSILON = 1e-6` — f32 rounding ставит exact-boundary score (16 violations → ровно 0.2) чуть ниже порога, epsilon держит knife-edge в lower-severity band (false-positive-first); (f) temp-ban threshold остался под историческим S2-P12 ключом `peer_ban_threshold` (back-compat), остальные keys — `peer_scoring_*`; длительности в `_sec` (TOML-эргономика, прецедент rate_limit); (g) `tick_at` оценивает **всех** peers (ADR «every peer», расширило S2-P12 «только connected»), но активные баны не пере-армируются (иначе `until` продлевался бы каждый tick) и just-unbanned получают grace одно окно (иначе cumulative счётчики ре-банили бы мгновенно — expiry был бы no-op); (h) тест «warn recovers»: recovery lever = улучшение latency (fraction-uptime у responsive пира всегда 1.0 — «uptime grows» из промпта покрыт store-level unit-тестом `ewma_converges_and_uptime_fraction_tracks_responsiveness`).

**Статус S2-P18 (2026-10-28)**: чек-лист **не обязателен** для S2-P18 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно: dispatch `protocol::decode_message` — чистая функция тег+bytes (нет time/RNG/I/O); удаление push/fallback-путей не оставило счётчиков и часов; сортировка не затронута. **Отклонения от literal спеки (FBP, зафиксированы в коммите)**: (a) premis промпта («Message enum с variants `GetBlockchain`/`Blockchain`») коду не соответствует — такого enum'а никогда не было, легаси v0.8.6 жил как текстовый протокол в монолите `src/lib.rs`; удалены inbound/outbound пути `GET_BLOCKCHAIN` и `UPDATE_BLOCKCHAIN:` (gossip push — вместе с ними: ADR-0023 §Bucket parameters закрепляет удаление `ChainGossip` за S2-P18), `MessageClass::ChainGossip` снят, ad-hoc dispatch в `handle_connection` заменён единым `protocol::decode_message`; (b) `UnknownMessage` реализован как variant нового `InboundMessage` в `crates/strangecoin-net/src/protocol.rs` (промпт явно разрешает `Ok(UnknownMessage)`): контракт — unknown payload (будущий тип или остаток v0.8.6) → **log + ignore, никогда crash/бан** (forward-compat; ADR-0022 violation scoring остаётся за malformed *известных* сообщений → `Err`); `KNOWN_TAGS` = registry 0x01..=0x0C (sync + ADDR + gossip/compact); (c) residual сохранён: `to_wire_json`/`BlockchainDeserialize` (serde-shape для S2-P20/snapshot sync), поля `balances`/`mempool_txs`/`pending_transactions` в `Incoming::CandidateChain`, `Inbox::push_inbound` (зарезервирован под S2-P19 gossip wiring); param `inbox` у `handle_connection` снят (enqueue остался только в sync loop). Pre-existing fmt-drift (S2-P14..S2-P17 не гоняли rustfmt: `rate_limiter.rs`/`config.rs`/`compact_blocks.rs`/`scoring.rs` и др.) в этом коммите НЕ правился — отдельный style-коммит по правилу §Common Gotchas (вне scope КГ S2-P18).

**Статус S2-P19 (2026-10-28)**: чек-лист **не обязателен** для S2-P19 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно. Пункты 1/2 выполняются: `sync_engine::spawn` — `tokio::spawn` без fallback (production-путь не менялся); connection loop (`peer/connection_loop.rs`) без clock/RNG в hot-path (только timeout-бюджеты как параметры + инжектируемый `Instant` в `reconcile_at`/`due_at`); эфемерные ключи — SeedResolver (нет OS CSPRNG). Пункт 3 не применим. Пункт 4: announcer/dial итерируют `connected_peers()`/`dial_candidates()` (sorted by `node_id`). Пункт 5: feature `deterministic_replay` отсутствует (doc-only, как в S2-P15/P17); воспроизводимость — pure-dispatch тесты + source-scan (`tests/async_migration.rs`), `cargo test -p strangecoin-net` 85 lib+integration (verified локально). **Отклонения от literal спеки (FBP, зафиксированы в коммите)**: (a) scope расширен до «живой» wiring, отложенной статусами S2-P12..S2-P16 (Noise responder accept + async read-loop + gossip/compact/Erlay dispatch + rate-limit production wiring + Noise-based sync dial) — по явному выбору пользователя; (b) **единый транспорт = Noise**: plaintext accept-путь монолита (`handle_connection`, `classify_request`) и plaintext HELLO-кодек (`encode_hello`/`parse_hello`/`HELLO_PREFIX`) удалены; Stage 1.5 plaintext-клиенты несовместимы (допустимо до тега `v2.0.0-stage2`, прецедент S2-P18); sync dialer — короткоживущая Noise-сессия (initiator), long-lived loops обслуживают sync-запросы и gossip; (c) sync-дайлер адvertise **только** `Capability::Noise` в HELLO — иначе серверный loop авто-шил Erlay-sketch в pull-driven сессию (записано в sync.rs docs; raw Noise-клиенты в тестах — так же); (d) `ErlayReconcile` — тег `0x0D` + бит `respond` (двухсообщенный раунд без ping-pong петель); (e) `Connection` хранит split-халфы (`OwnedWriteHalf` + parked `OwnedReadHalf` через `take_read_half`), `send_payload` удерживает transport-lock через encrypt **И** write (фикс nonce-порядка при конкурирующих отправителях — без него decrypt на приёмнике падает); (f) `BlockchainView` +`headers_from_height`/`blocks_by_hashes` (connection loop serving требует их; фасад делегирует); (g) foreign-HELLO теперь score-ится как protocol violation против аутентифицированного node_id (accept_inbound сажает unverified-запись до violation, т.к. register_connection ещё не вызван) вместо прежнего address-keyed ban монолита; (h) `Node` +3 поля (`peer_manager`/`gossip_state`/`reconciliation_state`), +dial/tick/announcer таски в `start_server` (announcer: `EventBus::subscribe_async` → `announce_tx`/CompactBlock per capability); (i) `sync_engine::run` height = `saturating_sub(1)` (hardening: пустой view не underflow'ит); (j) mining worker остаётся на dual-mode thread-fallback (full mining async — Stage 6+, §Key Constraints). Deferred-заметки S2-P12..S2-P16 («sends but does not receive», «wire carriage lands with S2-P19», «production call sites arrive with S2-P19») закрыты этим коммитом.

**Статус S2-P20 (2026-10-28)**: чек-лист **не обязателен** для S2-P20 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно: replay-цикл (`shadow/replay.rs`) — чистая свёртка над порядком блоков файла (нет `SystemTime`/`Instant`/`RNG`/сети); `compare` (`shadow/compare.rs`) — join по hash без clock/RNG; лоадер — one-shot file read. Feature `deterministic_replay` отсутствует (doc-only, как в S2-P15/P17/P19); воспроизводимость — pure replay/compare тесты (`tests/shadow.rs`, 7 passed, verified локально). **Отклонения от literal спеки (FBP, зафиксированы в module docs + коммите)**: (a) `--staging-url` хранится/логируется, транспорта нет (нет HTTP-клиента в workspace; сигнатура `replay_blocks(config, &dyn BlockchainView)`) — replay идёт против локального фасада `--data-dir`/`--chain-id` (`BlockchainFacade::open_local`, его же делегирует `test_support::create_test_blockchain_for_network`); (b) формат blocks-file — JSON array или JSON-lines, BOM-толерантный (спека формат не определяла); (c) `compare` join по block hash (спека молчит о matching key); (d) `NetError::Replay` — новый variant; (e) `max_blocks=0` → unlimited; exit codes CLI: 0 чисто / 2 divergences / 1 error; (f) staging-фасад — regtest-permissive валидация (`allow_grant_blocks`/`allow_zero_state_root`=true), strict mainnet-rule configs — Stage 4 CLI; (g) бинарь `strangecoin shadow replay` (имя `sc` — Stage 4), CLI-ветка `#[cfg(feature = "net")]`; (h) тесты 2/3 КГ («no divergence on same-reason reject», «divergence warning on mismatch») — compare-level на mock-данных, тест 1 — replay-level (спека: «simulated»).

**Статус S2-P21 (2026-10-29)**: чек-лист **не обязателен** для S2-P21 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно: fuzz-targets — чисто тестовый код (в production-пути не входят); сами таргеты ассертят детерминизм (round-1 handshake byte-identical для одного seed; decode-equality скетчей), RNG нет; wall clock только в erlay-таргете на `reconcile_at(now)` stamp (edge-паттерн `tick_at`). **Отклонения/статус (FBP, зафиксированы в fuzz/README + коммите)**: (a) 10-min local soak **not verified** — cargo-fuzz не строится на Windows host (libfuzzer-sys C++ под GNU g++, §fuzz/README «Why the dev machine cannot run cargo-fuzz»); fallback = stub-`fuzz_target!` harness: type-check4/4 + zeroed-input run 4/4, 0 panics (verified локально 2026-10-29), прецедент FBP08; CI matrix (9 targets ×600s) верифицирована только diff'ом `ci.yml` — CI-run с хоста неверифицируем; (b) новые fuzz-зависимости: `strangecoin-net` path-dep + `hex = "0.4"`, 4 × `[[bin]]` в `fuzz/Cargo.toml`; (c) верификационный harness — временный, вне репо (в артефакты не входит), подход описан в `fuzz/README.md`.

**Статус S2-P22 (2026-10-29)**: чек-лист **не обязателен** для S2-P22 (в списке §0 только 07/08/09/15/17), ревью выполнено добровольно: production-код не менялся (только `tests/` + `AGENTS.md`); все time-ассерты на injected clock (`tick_at`/`check_rate_at`/`reconcile_at`) + ручной clock `SimulatedNetwork` — **0 sleep**; порядок детерминирован (peers sorted по `node_id`, flood без RNG — `net_gossip` ассертит идентичные arrival offsets на втором прогоне). **Отклонения от literal спеки (FBP, зафиксированы в коммите)**: (a) КГ «cargo test --workspace < 240 sec total» трактован как budget на **6 новых файлов** (замер: 15 tests ≈ 0.7 s суммарно; полный workspace ≈10–12 мин по измеренному бюджету S2-P05 — §Workflow предписывает не расширять верификацию); (b) тесты в корневом `tests/` (literal путь спеки): `strangecoin-net` — default-on dep корня (прецедент `tests/network_id.rs`/`tests/rate_limit.rs`); crate-level тесты S2-P13..S2-P17 не дублируются — S2-P22 добавляет e2e-слой через config-маппинги (`Config::peer_manager_config()`/`rate_limit_config()`, «threshold from config.toml» из КГ) и root shim `strangecoin::network`; (c) `TestDir::new` не создаёт директорию — network.json-тесты вызывают `create_dir_all` явно (прецедент crate-хелперов `temp_dir`); (d) MITM/unverified — реальный loopback через `connect_to_peer`/`accept_inbound` + in-memory unpinned handshake.

---

## Stage 2 DoD Quick Reference

12 критериев DoD из ROADMAP3 Этап 2 (`prompt-stage2.md` §4, строки 1530–1550). Финальная верификация — S2-P24 ✅ (2026-10-29, все 12/12, evidence в `docs/stage2/STAGE2_SUMMARY.md` §1).

| # | Критерий | Evidence (после закрытия) |
|---|----------|---------------------------|
| 1 | Gossip работает (test: txs распространяются за ≤1 сек на 100 узлах) | `tests/net_gossip.rs` (S2-P22, 1 node → 100 simulated peers ≤1s, simulated clock) |
| 2 | Compact blocks (test: bandwidth reduction ≥50% vs naive) | `tests/net_compact_blocks.rs` (S2-P22, 100-tx block 1 MB → CompactBlock ~10 KB) |
| 3 | Erlay (test: peer reconciliation успешна) | `tests/net_erlay.rs` (S2-P22, 2 peers 1000 txs, 800 shared → 200 transmitted, ≥80% reduction) |
| 4 | Peer discovery: ≥8 peers ≤30 сек | `tests/net_helpers.rs` (S2-P22, SimulatedNetwork, multi-source bootstrap) |
| 5 | Handshake: incompatible peers отвергаются | `tests/net_noise_handshake.rs` (S2-P22, incompatible version/network_id rejected) |
| 6 | Peer scoring: malicious peers banned после N violations | `tests/net_peer_scoring.rs` (S2-P22, invalid blocks → temp ban, protocol violations → persistent ban) |
| 7 | Noise encryption: MITM обнаружен | `tests/net_noise_handshake.rs` (S2-P22, MITM with own Noise keys → NodeId mismatch → drop) |
| 8 | Rate limiting: spammer banned | `tests/net_rate_limit_integration.rs` (S2-P22, 1000 INV/s → banned after 5 violations / 60s) |
| 9 | Legacy messages удалены (no v0.8.6 backward compat) | `crates/strangecoin-net/src/protocol.rs` (GetBlockchain/Blockchain removed, S2-P18), `tests/protocol_deprecated.rs` |
| 10 | `crates/strangecoin-net/` создан, сеть перенесена | `crates/strangecoin-net/Cargo.toml` (workspace member, S2-P05), `src/network/mod.rs` (5-line re-export shim, S2-P06) |
| 11 | ADR-0020..0023 написаны (renumbered from ROADMAP3 plan ADR-0016..0019 — ADR-0016 занят Receipts Root in Block Header) | `docs/ADR/0020-noise-protocol-framework.md` (S2-P01), `0021-erlay-integration.md` (S2-P02), `0022-peer-scoring-algorithm.md` (S2-P03), `0023-rate-limiting-strategy.md` (S2-P04) |
| 12 | `Changelog.md` 2.0.0 + tag `v2.0.0-stage2` | `Changelog.md` (секция 2.0.0), `Cargo.toml` version 2.0.0, annotated tag (S2-P24) |

---

## Stage 2 Threat Model Extensions

Stage 2 закрывает следующие угрозы из `docs/security/THREAT_MODEL.md` (STRIDE v3.2, обновление в S2-P23):

| Threat ID | Описание | Mitigation (Stage 2) | Промпт |
|-----------|----------|----------------------|--------|
| **V-1** | Sybil attacks на P2P | Peer scoring 4-factor weighted + ban state machine (S2-P17), multi-source bootstrap (S2-P11) | S2-P11, S2-P17 |
| **V-2** | Eclipse attacks | Hard-coded seed IPs + DNSSEC validation + ADDR gossip (multi-source) | S2-P11 |
| **V-14** | Replay attacks на network messages | Noise transport encryption (ChaCha20-Poly1305 AEAD) + nonce counter | S2-P08 |
| **V-15** | Invalid blocks DoS | Peer scoring invalid block penalty + temporary ban after N violations | S2-P17 |
| **V-16** | Eclipse via DNS poisoning | Hard-coded seed IPs (not just DNS), DNSSEC validation via hickory-resolver, rotation of seeds | S2-P11 |
| **V-17** | Sybil flooding | Peer scoring + rate limiting (token bucket per peer, ban on exceed) | S2-P16, S2-P17 |
| **V-21 extension** | Non-deterministic network layer (форк консенсуса из-за различий в network RNG/handshake timing) | Determinism checklist (см. §Stage 2 Determinism Checklist выше) — обязателен для каждой новой network-функции | S2-P07, S2-P08, S2-P15, S2-P17 |
| **V-24** | Network MITM | Noise Protocol Framework XX pattern (mutual auth), Ed25519 static key for node_id auth, forward secrecy через ephemeral keys | S2-P07, S2-P08, S2-P09 |

**Residual risks (НЕ закрываются в Stage 2, переносятся в `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` в S2-P23)**: TLA+ формальная верификация network protocol (Stage 6), external audit (Stage 6), ZK-VM integration (Stage 6+ research), Block-STM parallel execution (Stage 3+).

---

## Stage 2 Invariant Extensions

22 инварианта из `docs/stage1.5/INVARIANTS_ENFORCED.md` (Stage 0/1/1.5 — 22/22 enforced, #20 fee-split deferred до Stage 5). **Stage 2 расширяет 3 инварианта** (S2-P23 обновил до 4-й колонки в `docs/stage2/INVARIANTS_ENFORCED.md`):

| # | Инвариант | Stage 1.5 baseline | Stage 2 extension |
|---|-----------|-------------------|-------------------|
| **#16** | P2P framing: length-prefixed, проверка размера ДО аллокации | protocol.rs `MAX_MESSAGE_SIZE` check ДО аллокации | **Расширено**: Noise encrypted framing — `encrypt_frame`/`decrypt_frame` with `MAX_MESSAGE_SIZE` check ДО аллокации (S2-P08), `tests/noise_transport.rs` |
| **#17** | Rate limiting: лимит сообщений/сек от одного пира; нарушение → бан | Stage 1 `rate_limiter.rs` per-message-type caps | **Расширено**: token bucket per peer + per-message caps (S2-P16) + peer scoring integration (ban state machine, S2-P17), `tests/net_rate_limit_integration.rs` |
| **#22** | Reproducible builds | release.yml CI gate + cosign signature | **Расширено**: v2.0.0-stage2 release pipeline (S2-P24), SHA256SUMS + cosign verify + SLSA L3 provenance, `docs/security/REPRODUCIBLE_BUILDS.md` |

**Все остальные 19 инвариантов — regression** (без изменений, проверяются в S2-P23). #20 fee invariant по-прежнему deferred до Stage 5.

**Итог Stage 2**: 22/22 invariants enforced (3 расширены: #16, #17, #22; 1 still deferred до Stage 5: #20).

---

## Build & Test Commands

**Windows host preamble (обязателен в КАЖДОМ shell-вызове перед cargo):**

```powershell
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"; $env:CARGO_HOME = "C:\rt\cargo_home"; cargo <...>
```

- PATH живёт в рамках одного shell-процесса — префикс добавляется **в том же вызове**, что и cargo (иначе: `error calling dlltool 'dlltool.exe': program not found` на windows-gnu raw-dylib крейтах — windows-sys 0.61, parking_lot — либо молчаливый `gcc exit 1` с пустым stderr в cc-rs build scripts: blake3, secp256k1-sys, wasmtime, eframe).
- msys64 даёт рабочую пару `dlltool.exe` + `as.exe` (rustup self-contained содержит dlltool БЕЗ as, а dlltool из тулчейна не может запустить as из-за кириллического профиля `C:\Users\ЗС` — CreateProcess падает).
- **Запрещено** ставить shim-директории (напр. `target/dlltool-shim`) в PATH перед msys64 — подменённый `as.exe` без своих DLL ломает cc-rs **молча** (gcc exit 1, пустой stderr, сборка падает без внятной ошибки).
- **Запрещено** выставлять `CC_*` / `AR_*` / `CFLAGS` env-vars в сессии — cc-rs делает `rerun-if-env-changed`, это инвалидирует fingerprint'ы ВСЕХ C-build scripts → многоминутная пересборка secp256k1-sys (precomputed_ecmult), blake3, wasmtime, eframe.
- **`CARGO_HOME=C:\rt\cargo_home` в preamble (S3-P05)**: тот же ANSI-готча GNU ld, что для sysroot (см. §Common Gotchas, windows-gnu linking), бьёт по путям реестра — root/vm-тесты линкуют `-L C:\Users\ЗС\.cargo\registry\...` (`.dll.a` windows-sys/winapi) и падают `ld: cannot find -lwindows.0.52.0` при `linker=gcc` (проявилось впервые в S3-P05: S3-P04 переключил линкер, а root/vm-тесты после этого не перелинковывались). Решение: junction `mklink /J C:\rt\cargo_home "%USERPROFILE%\.cargo"` (создан; пере-создавать при чистке профиля) + `CARGO_HOME` в preamble того же вызова. **Единообразие обязательно**: src-path registry входит в fingerprint — первый cargo-вызов нового сеанса под новым `CARGO_HOME` пересобирает registry-зависимости один раз (storage-крейт = полный rocksdb cold-цикл ~40 мин на режим), далее warm; чередование «с/без» `CARGO_HOME` между вызовами = повторные пересборки. CI/linux не затронут

```bash
cargo check                      # fast typecheck
cargo test --workspace           # all tests (workspace)
cargo clippy --all-targets -- -D warnings
cargo build
cargo build --release            # ≈30 мин cold с default features (gui+eframe+LTO) — только если требует КГ
cargo run --example canonical_decode_soak   # fuzz smoke (fallback; cargo-fuzz via CI job fuzz-canonical-decode)
```

**Стандартный цикл промпта** (Development Workflow §5): ровно команды из КГ промпта + `cargo test --workspace`. НЕ добавлять сверх КГ `cargo build --release` / repo-wide fmt / повторные полные прогоны без запроса — измеренные затраты на S2-P05: release cold ≈30 мин, полный `cargo test --workspace` ≈10–12 мин, clippy ≈1 мин, check ≈2–4 мин.

**Тайминг-бюджет (измерено, S2-P05, тёплый кэш unless noted):**

| Команда | Время |
|---------|-------|
| `cargo check --workspace` | 2–4 мин (после fmt — полная перепроверка) |
| `cargo clippy --all-targets -- -D warnings` | ≈1 мин |
| `cargo test --workspace` | ≈10–12 мин network-tests (193с + 292с), НО single-run пересек 25 мин на S2-P11 (пересборка + core lib suite 284с) — гонять чанками: `-p strangecoin` (root) → `-p strangecoin-core` → `-p strangecoin-vm-wasm` → `-p strangecoin-net` → `--doc`, каждый `cmd /c "... > target\x.log"` |
| `cargo build --release` | ≈30 мин cold (первый с gui-default: eframe+wgpu+LTO); далее инкрементально + LTO |
| `cargo fmt --all -- --check` | секунды (см. §Common Gotchas про fmt drift) |
| `cargo check/test/clippy -p strangecoin-storage` (S3-P04..S3-P06) | **cold ≈27–47 мин** (librocksdb-sys C++ 348 .cpp/цикл; измерено S3-P04 30m12s–51m45s, S3-P05: test 37m54s, clippy 42m10s, **S3-P06: test 47 мин** — первый cargo-вызов сеанса под `CARGO_HOME=C:\rt\cargo_home` = полный cold, **clippy 27m03s**); warm (fingerprint'ы те же): test ~1–2.5 мин (с прогоном 25 тестов), clippy ~2 с. **Каждый отдельный unit-режим (test/check/clippy/doctest) и каждый сменённый env-fingerprint (linker/rustflags/CARGO_HOME-src-path) = свой cold-цикл заново** |

Добавлены S2-P21: 4 network fuzz targets — `noise_handshake`, `gossip_inv`, `compact_blocks_fill_up`, `erlay_reconciliation` (каждый 600s в CI matrix ubuntu-latest, cargo-fuzz 0.13.2, matrix 9 targets). Добавлены S2-P22: 6 integration test files — `tests/net_{noise_handshake,gossip,compact_blocks,erlay,peer_scoring,rate_limit_integration}.rs` + `tests/common/net_helpers.rs` (15 tests, green).

---

## Running the Node

```bash
# Headless runtime (net + vm-wasm default-on; gui default-on после S2-P05 — бинарь включает GUI-код)
STRANGECOIN_WALLET_PASSWORD=xxx cargo run -- --headless
# GUI client (feature gui входит в default после S2-P05; --no-default-features + --features gui для точечной сборки)
cargo run --features gui
```

**Важно про `net` feature** (после S2-P05): `net` — default-on. Серверная сборка `--no-default-features` **НЕ поддерживается на Stage 2** (net обязателен; без него Create/Call txs проходят, но узел не может подключиться к сети). Stage 4+ введёт feature для «headless + offline-tools» mode (light node без net).

---

## Test Notes

- Integration tests live в top-level `tests/` (not in `src/main.rs`)
- Core unit tests: `crates/strangecoin-core/src/**` and `crates/strangecoin-core/tests/`
- BF-S3-P02 tests: `crates/strangecoin-core/tests/account_codec.rs` (golden EOA/contract, proptest round-trip, strict-negative decode), `tests/account_codec_migration.rs` (v1 JSON БД → one-shot binary rewrite + meta flip + idempotent reopen), `crates/strangecoin-storage/tests/rocks_engine.rs::legacy_schema_v1_is_accepted_for_the_rewrite_window`, snapshot unit `version_one_snapshot_is_rejected_with_regenerate_hint` + бинарный forge-тест
- Storage tests (S3-P04): `crates/strangecoin-storage/src/engine.rs` `#[cfg(test)]` — MemoryEngine (in-memory BTreeMap-per-CF mock, Send+Sync через Mutex) + 7 unit-тестов (roundtrip/delete-idempotent/CF-isolation/batch/sorted-iteration/prefix-filter/CF-ordinals). S3-P05: `crates/strangecoin-storage/src/schema.rs` `#[cfg(test)]` — key-codec unit-тесты + proptest (BE-height ordering, mempool sender-prefix contiguity, index-subspace non-collision, address-codec injectivity, determinism); dev-dep `proptest = "=1.11.0"`. S3-P06: `crates/strangecoin-storage/tests/rocks_engine.rs` — реальный RocksDbEngine на tempfile (6 тестов, включая schema-guard fail-closed и crash smoke через subprocess `abort()` — child-нога того же теста перезапускается по env-var, parent reopen доказывает WAL-restore; `#![cfg(feature = "rocksdb")]` для `--no-default-features`); S3-P07: `tests/per_block_writes.rs` (counting-mock engine: adopt = O(changed records), state_history pre-apply верификация) + `tests/mempool_persistence.rs` (mempool CF prefix-load + delete-on-mine через reopen + config storage.path/engine wiring) + `tests/address_migration.rs` переписан на `seed_legacy_leveldb` + `engine = "leveldb"` (transitional; S4-res-P04: фикстуры теперь пишутся прямо в RocksDB); S3-P08: `tests/leveldb_migration.rs` удалён в S4-res-P04 (окно миграции закрыто), `tests/address_migration.rs` переписан снова — фикстура мигрируется авто-ран'ом, runtime-миграции Stage 1 отрабатывают поверх конвертированного состояния, Stage-0 `HashMap<String,u64>`-балансы покрывают dual-format decode миграции; `tests/mempool_persistence.rs` — leveldb-нога удалена; S3-P09: `tests/indices.rs` (5 тестов: O(1) lookups positive/negative + raw-байты через reopen-движок, двусторонний reorg adopt/revert с coinbase-фильтром, contract storage-root cache через facade deploy/call + loader-skip reopen, backfill после wipe индексов, `#[ignore]` bench-smoke 10k lookup'ов); S3-P10: `crates/strangecoin-storage/tests/write_batch_bench.rs` (test-based microbench вместо criterion — FBP, ratio 719.7x local) + `crates/strangecoin-storage/tests/crash_recovery.rs` (kill-sweep `k∈{0,1,5,50}` атомарность batch'ей + tip-consistency + stale-LOCK auto-release, child-leg через env-var) + `src/cache.rs` unit-тесты (7: hit/invalidate/evict/state-bypass/capacity-0/iterate-bypass) + monolith `tests/lru_cache.rs` (3: warm block_by_hash, reorg-invalidate, capacity-0); S3-P11: `crates/strangecoin-core/tests/witness.rs` codec-тесты (round-trip, order-independence, golden vector `WITNESS_FORMAT_VERSION=1`, negative decode: version/unsorted/truncated/trailing/absurd-count, decoded-real-witness-verifies) + monolith `tests/stateless_light_client.rs` (3: light verify без полного state + facade verify, corrupt proof byte → `WitnessVerificationFailed`, stripped touched address → `WitnessVerificationFailed`); S3-P12: `crates/strangecoin-storage/src/pruning.rs` unit-тесты (window delete + archival/disabled/zero-window no-ops + marker lifecycle + детерминизм + should_sweep truth-table) + monolith `tests/pruning.rs` (6: window delete + negative state/blocks/meta, no-op matrix + determinism/idempotency, marker на реальном RocksDB, disk-usage smoke keys-vs-bytes deviation, adopt-path trigger e2e через set_pruning + reopen raw, archival-facade no-prune) + config-тесты в `src/config.rs` (`pruning_*` defaults/parse/archival-mapping + `removed_node_mode_key`); S3-P13: `tests/snapshot_sync.rs` (6: export/import restore + direct-blocks catch-up + forged-body/corrupt-checksum/wrong-network-id rejected + import requires fresh db); S3-P15: verification-прогоны чанками (`target/s3p15_*.log`, evidence — `docs/stage3/STAGE3_SUMMARY.md` §3)
- MCP tests (AI-P02): `tests/mcp_server.rs` (8 green: `mcp_stdio_get_block_round_trip` 3-node byte-identity, `mcp_http_sse_auth` Noise-XX over POST via oneshot, `mcp_response_signature`, `mcp_cli_reference_compat` env-gated `STRANGECOIN_MCP_CLI_TEST=1` + always-on `mcp_lifecycle_mcp_cli_sequence`, `mcp_determinism_3_nodes`, `mcp_subscribe_events_sse`, `mcp_resource_chain_tip`) + `crates/strangecoin-mcp` unit (10) + `tests/determinism.rs` (feature `determinism-fuzz`, 2); root dev-deps `tower = "=0.5.3"`, `http-body-util = "=0.1.5"`; stdio-тесты гоняются на `tokio::io::duplex` (EOF виден только после с drop ОБЕИХ половин — иначе hang)
- ACP tests (AI-P03): `tests/acp_messages.rs` (16 green = 8 acp + 8 вложенных example-тестов; `#![cfg(all(feature = "net", feature = "vm-wasm"))]`; WAT контракта подключается через `#[path = "../crates/strangecoin-vm-wasm/examples/escrow_vault.rs"]` — один источник на example + e2e) + `cargo test -p strangecoin-net --features acp` (86 lib: codec/envelope/nonce units) + `cargo test -p strangecoin-vm-wasm --example escrow_vault` (8: deposit/release/refund matrix, value-binding drain-guard) + fuzz `acp_handler` (stub-harness, CI-only coverage run); фасад-тесты деплоят контракт **craft-блоком с 0-based nonce** (`test_support::craft_block_with`) — mempool-деплой (1-based) мисключает `collect_block_codes` (латентный off-by-one, см. CHANGES AI-P03 §7); settlement-адаптер в тестах проверяет receipt status (тихий Failed = fail)
- UI tests (UI-P03): `crates/strangecoin-ui/tests/screens/wallet_a11y.rs` (wallet screen WCAG gate: 3 tabs + filter/pagination/ABI controls, light/dark) + `tests/wallet_backend.rs` (root e2e: in-process adapter over `create_test_blockchain` — balance, submit-transfer, history, batch fail-closed) + `crates/strangecoin-ui/src/{backend,screens/wallet,components/table}.rs` unit-тесты; `tests/two_clients.rs` не трогается (гейт §8.3 #5)
- SDK tests (S4-core-P03): `crates/strangecoin-sdk/tests/sdk_core.rs` (RPC read+WS coverage against real `JsonRpcServer`/`MockChainBackend`, verify match/mismatch, ABI macro+codegen deterministic, in-memory signature, devnet determinism) + `crates/strangecoin-cli/tests/cli_subcommands.rs` (`new→test` без ноды + byte-identical rerun, `--soak`, verify exit 2) + root `tests/sdk_e2e.rs` (реальный узел с `[rpc] enabled`, SDK deploy→mempool, replay `-32042`); root dev-dep `strangecoin-sdk`
- Devnet tests (S4-core-P04): root `tests/devnet_e2e.rs` (4: prefund 10×1000 via `eth_getBalance`, `mine 100` byte-identical + `timestamp=height`, fork state root, DEV-tx rejection on testnet backend) — subprocess `sc devnet start` с `TestDir`/`random_port`, `tests/two_clients.rs` не трогается; SDK `sdk_core.rs` (+3: prefund/supply, 100-block determinism, fork); API `sc.rs` (+2: `-32044` и param bounds); unit в `src/cli/devnet.rs` (3) и `src/devnet_core.rs` (2)
- Explorer tests (S4-core-P05): `crates/strangecoin-api/tests/explorer_rest.rs` (4: pagination determinism, search golden + counting-backend O(1) proof, injected-clock rate limit, 405 write refusal + cache/honesty fields) + `explorer_openapi_sync.rs` (2: code ↔ YAML route/param sync; CI step in `.github/workflows/ci.yml`, CI-run локально неверифицируем); root config-тесты `[explorer]` defaults/parse/invalid. Feature `explorer` не входит в `default` — тесты гонять с `--features explorer`
- VM tests: `crates/strangecoin-vm-wasm/tests/**` (wasmi e2e; `wasmtime` is dev-only differential oracle, never linked into production binary)
- Network tests (S2-P22): `crates/strangecoin-net/tests/**` + `tests/net_*.rs` (6 файлов, 15 tests) + `tests/common/net_helpers.rs` (SimulatedNetwork + MockPeer + simulate_gossip_propagation + MockView + builders); S2-P19: `crates/strangecoin-net/tests/{connection_loop,async_migration}.rs` (live loop + source-scan) + Noise-клиенты в `tests/{network_id,rate_limit}.rs`; S2-P20: `crates/strangecoin-net/tests/shadow.rs` (simulated replay/compare, 7 tests)
- Faucet web + docs-site tests (S4-ui-P03) + landing gate (ADR-0036 Amendment D): `tools/faucet/web/tests/` (6 файлов, 16 зелёных: client/error-code map, captcha matrix, i18n parity, golden snapshot, smoke, axe 0 critical — portable Node 22.23.5); `python docs-site/generate.py --check` (16 файлов byte-identical), `check_links.py` (30 relative links OK), `check_snippets.py` (4 копии mcp.json), `check_landing.py --root .` (landing `docs-site/landing/`: 50 links/assets, 4 star CTA, OG/Twitter/canonical/JSON-LD, `assets/social-preview.png` real 1280×640 PNG); root `tests/faucet_explorer_e2e.rs` (`--features explorer`, один facade на 3 listener'а, `height: null`) + `tests/docs_quickstart_smoke.rs` (cookbook mcp.json → реальный `--mcp-stdio`, 7 tool names); Pages deploy — CI-only
- Tests create temporary databases (RocksDB; legacy LevelDB — только фикстуры миграции в системном temp/порт-директории) in system temp dir — not `target/debug/`
- **Block-фикстуры должны нести canonical `hash`** (S3-P08): `serialize_block` исключает поле `hash`, `deserialize_block` пересчитывает его из header bytes (BUG-S1-007) — фейковый hash в fixture валит tip cross-check при загрузке пер-блочной схемы
- Network tests use `NETWORK_TEST_LOCK` (write `network.json` next to test exe)
- Real TCP nodes, random ports; no mocks
- `proptest` for property tests (core consensus, chain_selector, state round-trip, merkle, witness, abi types)
- Run tests via `cargo test --workspace` (single-package `-p` runs may rebuild dev-deps differently on this Windows host)

---

## Current Architecture (Stage 2 complete)

```
crates/strangecoin-core/src/     # pure core, 0 I/O
├── lib.rs            # modules + re-exports (incl. VmExecutor)
├── types.rs          # Block, BlockHeader, Transaction (Transfer/Create/Call), AccountState (EOA/Contract)
├── serialize.rs      # canonical binary (blake3), FORMAT_VERSION, merkle_root, receipts
├── consensus.rs      # chain_id, U256, retarget, MTP, CURRENT_CONSENSUS_VERSION, MAX_CODE_SIZE
├── state/            # inner (apply/unapply + apply_block_with_vm), sparse_merkle.rs, contract_storage.rs, witness.rs (S3-P11 wire codec: `serialize_state_witness`/`deserialize_state_witness`, `WITNESS_FORMAT_VERSION=1`)
├── economics/        # emission.rs, fee_market.rs (Stage 5 stub)
├── governance/       # scip.rs (SCIP + activation height)
├── abi/              # JSON ABI (S1.5-P12): AbiDocument, head/tail encode/decode, blake3 method_selector
├── chain_selector.rs # fork choice: work → timestamp → hash
├── address.rs        # bech32 (sc1/tsc1/rsc1)
├── escrow.rs         # EscrowVault calldata codec (AI-P03): flat layout + selectors + `escrow_id = blake3(deposit_calldata)[0..8]` + unit tests — one source for AcpHandler, WAT contract, tests
├── vm/               # VmExecutor trait, ExecutionContext/ExecutionResult/Receipt, gas (BLOCK_GAS_LIMIT), limits
└── error.rs          # CoreError

crates/strangecoin-vm-wasm/src/  # wasmi runtime (feature vm-wasm, default-on)
├── lib.rs            # WasmiExecutor (register_code, insert_abi, execute; precompile routing)
├── gas.rs            # instruction counting + host-call weights (ADR-0014; +`HostCallWeight::Value` = `sc.value` AI-P03)
├── host/             # 14 host functions: crypto/ storage/ calls/ context (+ `value` AI-P03)/ logs/
└── precompiles/      # 0x01..0x07 (bls_aggregate NotImplemented until Stage 7)
└── examples/escrow_vault.rs # AI-P03: EscrowVault WAT contract (self-dispatch in `main`, deposit value-binding via `sc.value`, duplicate-id guard, timeout/mutual refund) + 8 unit tests + smoke `main` (cfg'd out under test — `#[path]`-included by tests/acp_messages.rs)

# EXISTING crate (S2-P05 создал scaffolding; S2-P06 мигрировал
# protocol/rate_limiter/sync/sync_engine; S2-P07..S2-P24 наполнили — Stage 2 complete):
crates/strangecoin-net/src/      # network runtime (feature net, default-on после S2-P05)
├── lib.rs            # pub mod declarations + NetError/BlockchainView re-export; NetworkHandle/NetworkConfig — later
├── error.rs          # NetError: Handshake/Transport/Peer/Protocol/RateLimit/Discovery (S2-P11) + From<io::Error>/From<snow::Error>/From<NoiseError>
├── blockchain_view.rs # trait BlockchainView (S2-P06: разрыв цикла network↔blockchain) + mempool_tx/block_by_hash (S2-P13) + mempool_txs (S2-P14) + headers_from_height/blocks_by_hashes (S2-P19, connection-loop serving)
├── protocol.rs       # framing + wire codecs (migrated S2-P06; encrypt_frame/decrypt_frame S2-P08; InboundMessage/decode_message + UnknownMessage forward-compat S2-P18)
├── protocol/hello.rs # HELLO message + capabilities negotiation (S2-P10)
├── protocol/acp.rs   # ACP envelopes (AI-P03, feature `acp`): 4 messages tags `0x0E..=0x11`, AcpEnvelope with secp256k1 sig over `blake3(canonical_json({message, sender_agent_id}))`, 64 KiB cap
├── noise/mod.rs      # NoiseError (S2-P07, Replay — S2-P08; Auth расширен S2-P09) + pub mod auth/handshake/transport + crate-internal ephemeral
├── noise/auth.rs      # NodeId=blake3(pubkey), NodeKeypair (from_keystore/from_seed, sign), verify_node_id — S2-P09
├── noise/ephemeral.rs # SeedResolver: HKDF-выведенный детерминированный ephemeral RNG вместо OS CSPRNG (S2-P09, чек-лист #2/#3) + noise_static_seed (Noise X25519 static = HKDF(seed, "noise_static_v1"), S2-P12)
├── noise/handshake.rs # NoiseHandshake XX state machine (S2-P07) + auth-blob rounds 2/3 → (NoiseTransport, NodeId) (S2-P09)
├── noise/transport.rs # NoiseTransport: AEAD framing, monotonic nonces, anti-replay, rekey (S2-P08)
├── discovery/mod.rs  # multi-source bootstrap: ≥3 sources параллельно, union ≥8 peers за ≤30s бюджет (S2-P11; DoD #4)
├── discovery/seeds.rs # SeedConfig { hard_coded_ips, dns_seeds, dnssec_required, default_port } + load_seeds из network.json (V-16)
├── discovery/dnssec.rs # DnssecResolver (hickory =0.26.3, opts.validate) + apply_dnssec_policy — reject не-Secure answers (S2-P11)
├── discovery/addr_gossip.rs # ADDR wire [0x05] + AddrBook (unverified→mark_verified) + AddrSender trait + broadcast_known_addrs (S2-P11)
├── peer/mod.rs       # store/manager/pool/scoring/connection_loop split (S2-P12; scoring — S2-P17; loop — S2-P19)
├── peer/store.rs     # PeerStore: PeerRecord (uptime fraction: observed/responsive, anchor — S2-P17) + BanRecord/BanReason + network.json known_peers/banned_peers (ADR-0022)
├── peer/scoring.rs   # ADR-0022 weighted formula: ScoringConfig (peer_scoring_* tunables), compute_score/decide/update_score, latency EWMA + uptime accrual, BanDecision ladder (S2-P17)
├── peer/manager.rs   # PeerManager: connect_to_peer = TCP+Noise XX+HELLO dial + accept_inbound = responder handshake + HELLO (S2-P19), ban state machine (warn→temp 1h→persistent 30d, config.scoring), tick/tick_at (clock injection, все peers + grace unbanned, S2-P17), record_{invalid_block,protocol_violation,rate_violation,latency}, apply_rate_verdict (S2-P16), send_to_peer (S2-P13), impl AddrSender (S2-P12)
├── peer/pool.rs      # Connection (split halves: OwnedWriteHalf + parked OwnedReadHalf; transport lock через encrypt И write — nonce-order fix S2-P19) + ConnectionPool: per-IP-range Sybil cap V-17 (IPv4 /24, IPv6 /64) (S2-P12)
├── peer/connection_loop.rs # S2-P19: async per-connection worker — decrypt → rate-limit (check_rate/check_class + apply_rate_verdict) → dispatch (GET_HEADERS/GET_BLOCKS serving, gossip INV/GET_DATA/TX/BLOCK, compact-block fill-up + GET/BLOCK_TXN, Erlay sketch exchange, UnknownMessage ignore, ACP dispatch (AI-P03 `acp` feature))
├── gossip/           # mod.rs (GossipMessage dispatch + GossipState), inv.rs (INV/TX wire), get_data.rs (GET_DATA/NOTFOUND), broadcast.rs (announce_tx/block + handle_inv/get_data) — S2-P13; compact_blocks.rs (BIP 152 short IDs + fill-up, S2-P14); erlay/ (S2-P15)
├── rate_limiter.rs   # token bucket per peer + per-message caps + violation window + ban threshold (ADR-0023, S2-P16; заменил sliding window S2-P06) + ACP sub-buckets `MessageType::Acp*` (spec §7, AI-P03)
├── acp/              # AI-P03 (feature `acp`): handler.rs (pipeline: decode → envelope auth → party/direction → nonce write-ahead → escrow #24 → settlement; AcpReject scoring classes), nonce.rs (AcpNonceStore + MemoryNonceStore), mod.rs (EscrowAction + EscrowSettlement trait + NoopEscrowVault до AI-P04)
├── sync.rs           # headers-first sync (migrated S2-P06; Noise short-lived session + encrypted HELLO, S2-P19)
├── sync_engine.rs    # sync engine + trait EventSink (migrated S2-P06; thread-fallback удалён S2-P19 — только tokio::spawn)
└── shadow/           # mod.rs (pub mod + re-exports), replay.rs (ReplayConfig/ReplayReport + replay_blocks + blocks-file loader JSON array/JSON-lines, S2-P20), compare.rs (BlockStatus/BlockResult/DivergenceReport + compare divergence detector, S2-P20)

# NEW crate (S3-P04 создал scaffolding; S3-P05 наполнил schema; S3-P06 наполнил backend):
crates/strangecoin-storage/src/  # storage runtime (feature rocksdb, default-on)
├── lib.rs            # pub mod engine/schema/pruning/rocks (rocks под cfg feature); re-exports StorageEngine/Cf/WriteBatchOp/StorageError + RocksDbEngine (cfg) + schema key constructors/SCHEMA_VERSION/KeyPrefix + pruning::{sweep,should_sweep,PruningConfig}; module docs со ссылкой на ADR-0024/0008/0025/0026
├── engine.rs         # trait StorageEngine (Send+Sync, &self write_batch) + Cf (7 CF per ADR-0024, +name() S3-P06) + StorageError (Io/Rocksdb[feature]/Corrupt/SchemaVersion) + #[cfg(test)] MemoryEngine (Mutex<[BTreeMap;7]>) + 7 unit-тестов
├── schema.rs         # S3-P05 + BF-S3-P02: SCHEMA_VERSION=2 (v1 — читаемая legacy-версия), LEGACY_SCHEMA_VERSION_V1=1, KeyPrefix (index-subspace tags: BlockHashIndex/TxIndex; primary-ключи голые per ADR-0024), pure key-конструкторы (BE heights/nonces) + decoders + unit/proptest-тесты
├── pruning.rs        # S3-P12: PruningConfig (serde [pruning], archival skip) + PruneReport + should_sweep (stateless tip%cadence) + sweep (height-window delete, expiry-marker create/refresh/remove, один атомарный batch, tracing::info) + 6 unit-тестов
└── rocks.rs          # S3-P06 + BF-S3-P02: RocksDbEngine { db: rocksdb::DB } — open (7 CF descriptors, dynamic_level_bytes на DB+каждом CF, schema-version guard: fresh→init 2 / v1→читается до rewrite / любая другая→SchemaVersion / bad-len→Corrupt, без auto-upgrade в движке), get/write_batch (атомарный WriteBatch)/iterate_prefix (forward seek + take_while, НЕ prefix_iterator_cf — без prefix-extractor не режет)/flush (все 8 CF — девиация от literal default_cf, зафиксирована)/Drop→flush; тесты — `tests/rocks_engine.rs`
crates/strangecoin-storage/tests/rocks_engine.rs  # S3-P06: 6 тестов (fresh-init guard, round-trip per CF + reopen, batch 100 ops atomicity, prefix order/CF isolation + BE-height, SchemaVersion/Corrupt fail-closed, crash smoke: child abort() + parent reopen WAL restore — девиация от literal mem::forget, зафиксирована)
cache.rs            # S3-P10: CachedEngine<E> — LRU decorator поверх Blocks/Transactions point-get (invalidate на write_batch, iterate_prefix bypass, capacity 0 = off; state CF НЕ кэшируется — StateCache в RAM); 7 unit-тестов
crates/strangecoin-storage/tests/crash_recovery.rs  # S3-P10: kill-sweep child-process suite (атомарность батчей + tip + stale LOCK auto-release)

# NEW crate (AI-P02 создал; ADR-0029):
crates/strangecoin-mcp/src/  # MCP (Model Context Protocol) server (root feature `mcp`, default-on Stage 4)
├── lib.rs            # McpBackend trait + McpServer JSON-RPC 2.0 dispatch (initialize/tools/list|call/resources/list|templates/list|read/ping/shutdown) + McpEvent/EventFilter + подписанный envelope {result|error, signature, signer} (V-43)
├── signing.rs        # canonical JSON (serde_json::Value → BTreeMap = sorted keys, #23) + Ed25519 sign/verify (RFC 8032 deterministic) + verify_envelope
├── stdio.rs          # newline-delimited JSON-RPC поверх AsyncRead/AsyncWrite (spec §4.1; stdout только протокол, логи в stderr); subscribe_events → push-task с signed notifications
├── http_sse.rs       # axum router: POST /mcp/handshake (Noise-XX по POST) + POST /mcp (base64 encrypt_frame, X-Mcp-Session) + GET /mcp/events (SSE, событие = encrypted+signed); `serve()` для node-wiring (axum не уходит в root)
├── auth.rs           # Noise-XX responder/initiator state machines поверх HTTP POST (3 раунда) + derive_id = blake3(handshake_hash‖counter) — без RNG
├── tools/            # 7 tools: get_block, get_balance, get_nonce, submit_tx, call_contract, estimate_fee, subscribe_events (pure functions over McpBackend)
├── resources/        # 4 resources: chain://tip, chain://block/{h|hash}, chain://tx/{txid}, chain://contract/{addr}
└── tests/determinism.rs  # feature `determinism-fuzz`: N=3 mock-backend cross-check всех dispatch-путей (byte-identical + signature verify)

# MCP-wiring в монолите (AI-P02):
src/blockchain/mcp_backend.rs  # #[cfg(feature="mcp")] impl McpBackend for BlockchainFacade — O(1) block_by_height (blocks CF), pending_balance (mempool-арифметика), submit_tx→apply_tx, read-only VM call → общий хелпер `src/blockchain/read_only.rs` (UI-P03, используется и MCP, и wallet-адаптером), tx+receipt (receipt только для tip — нет receipts CF), contract info, subscribe_events (NodeEvent→McpEvent: BlockApplied→TxConfirmed/EventLog-derivation)
src/blockchain/read_only.rs    # UI-P03: `read_only_call(facade, address, calldata, gas)` — изолированный VM-фрейм (read_only=true, снапшот state), `ReadOnlyError::{NotFound,Rejected}`; перенесено из mcp_backend.rs без семантических изменений
src/cli/mcp_stdio.rs  # `strangecoin --mcp-stdio [--mcp-data-dir <path>]` — MCP-only child process (spec §4.1; RocksDB exclusive → узел не должен держать тот же storage.path)
src/config.rs         # `[mcp]` table (enabled=false default, transport, http_listen; validate: transport-enum + SocketAddr) + run_async: stderr- tracing при --mcp-stdio, stdio-ветка после config load, in-process HTTP listener при `[mcp] enabled` (identity = node Ed25519 keypair)

# NEW crate (UI-P02 создал; UI-P03 добавил backend seam + wallet screen):
crates/strangecoin-ui/src/  # professional UI (root feature `ui`, default-on Stage 4)
├── lib.rs            # UiBackend trait + EframeEguiBackend + App (screen routing stubs) + re-exports; `backend` module (UI-P03)
├── tokens.rs/theme.rs/i18n.rs  # design tokens, ThemeManager (persist `[ui] theme`), Localization (fluent, 152 ключа × en/ru/zh после UI-P03)
├── accessibility.rs/focus.rs   # детерминированный pure-Rust WCAG AA gate (hard gate) + 44×44/focus metadata; axe-core — opt-in advisory (`a11y-axe`)
├── backend.rs        # UI-P03: `WalletBackend` seam (eth_* shapes) + `TxRecord`/`ContractRecord`/`AbiMethod`/`BatchCall`/`WalletError` + детерминированный `MockWalletBackend`; `estimate_fee=0`, `submit_batch` fail-closed
├── components/       # 14 компонентов; table.rs — typed `cell_renderer` hook (UI-P03) при сохранении placeholder-снапшотов
└── screens/          # 5 экранов; wallet.rs (UI-P03) — 3 таба на backend: send/history/contracts + filter/pagination + ABI viewer + nav-seam в TxDetail
crates/strangecoin-ui/tests/{a11y_audit,component_snapshot,screens_a11y,wcag_contrast,screens/wallet_a11y}.rs  # WCAG gate + 28 insta snapshots + wallet screen audit

# NEW crates (S4-core-P03): developer SDK + cargo subcommand
crates/strangecoin-sdk/src/  # strangecoin-sdk — Rust core lib (no ADR: precedent rpc_api.md)
├── lib.rs            # pub mod abi/contract/devnet_core/error/rpc/wallet + re-exports
├── rpc/client.rs     # async RpcClient: hand-rolled HTTP/1.1 POST /rpc + tokio-tungstenite WS /ws; 13 eth_* reads + 4 sc_* + sendRawTransaction + eth_subscribe/unsubscribe; typed RPC codes -32601..-32047
├── wallet.rs         # Wallet wrapper over HdKeystore (P02) + InMemorySigner (impl strangecoin_wallet::Signer, not a second trait)
├── contract.rs       # ContractFactory: ABI encode, sign, create_with/call, derive_contract_address, verify via eth_getCode + blake3
├── abi.rs            # contract_abi!/sc_mutability! (macro_rules), generate_rust_client (deterministic sorted codegen), write_json_abi
├── devnet_core.rs    # in-process regtest: open_local + DEV-only deterministic mnemonic + craft_block_at (injected timestamp, P04 ещё открыт); WAT via read_only_call
└── error.rs          # SdkError (Rpc/Wallet/Core/Abi/Node/ReadOnly/VerifyMismatch/...)
crates/strangecoin-cli/src/  # [[bin]] cargo-strangecoin (separate package — no GUI/MCP/UI deps)
├── main.rs           # manual arg parsing (no clap), strips leading `strangecoin` from cargo subcommand invocation
├── commands.rs       # new/test/deploy/verify/fuzz; fuzz = honest cargo-fuzz wrapper + --soak deterministic harness
├── config.rs         # [networks.<name>] rpc/ws from config.toml or --rpc/--ws overrides
└── template.rs       # compile-time embedded templates/contract files, {{name}} substitution
templates/contract/   # Cargo.toml + rust-toolchain.toml + src/lib.rs (ABI_JSON + abi!) + contract.wat + tests/contract.rs + README.md; self-contained, no workspace path deps

# NEW crate (S4-core-P07): derived-data index + GraphQL (ADR-0024 Amendment B)
crates/strangecoin-indexer/src/
├── lib.rs            # pub mod chain/graphql/model/schema/service/store/subgraph; strangler boundary (net/monolith-free)
├── schema.rs         # IndexPrefix tags, BE height/u32 keys, cursor codec; node SCHEMA_VERSION=2 untouched
├── store.rs          # IndexerStore over RocksDbEngine at [indexer] path; point-gets + sorted prefix scans; Phase A delete_height_ops (subgraph sweep via 0x0B); IndexerActivityClient (ActivityIndex impl)
├── chain.rs          # IndexerChainView trait (facade adapter in `src/indexer_bridge.rs`)
├── service.rs        # IndexerEvent/IndexerService: EventBus-driven ingest, bootstrap, idempotent reindex, S3-P09 reorg Phase A/B, ACP/batch/faucet activity
├── subgraph.rs       # BF-S4-P03: declarative TOML loader/validator + transform (topic/data/literal only, no arbitrary code)
├── graphql.rs        # async-graphql =7.0.17 Query/Subscription + axum /graphql + /graphql/ws; deterministic height ordering/page caps; subgraphEntities
src/indexer_bridge.rs # S4-core-P07: facade→IndexerChainView, NodeEvent→IndexerEvent bridge, EventBusAcpSink (net AcpActivitySink)
src/events.rs         # NodeEvent::AcpActivity variant (feature `indexer`, chain-derived fields only)

src/                  # node monolith (orchestrator)
├── lib.rs            # Node (+peer_manager/gossip_state/reconciliation_state, S2-P19), mining, P2P orchestration: accept → PeerManager::accept_inbound → run_connection, dial/tick/announcer tasks, sync_blockchain через Noise (network-импорты идут через network shim → strangecoin-net); CLI dispatch (`--print-genesis-hash`, `shadow replay` S2-P20, `devnet …` S4-core-P04); ACP wiring (AI-P03: AcpHandler built in start_server, acp field on both ConnectionContext sites, NoopEscrowVault) + test_support::{craft_block_with, craft_block_at, advance_height} (VM-aware crafted blocks; `craft_block_at` — S4-core-P03 injected timestamp for deterministic tooling)
├── blockchain/       # facade, block_executor (gas-limit enforcement), state_cache (persistence: open/load/save S3-P07 + S3-P08 auto-run хук `migrations::auto_migrate_legacy` перед открытием + tip-less загрузка state для chain-less legacy + S3-P09 index maintenance: hash→height / txid→(height,index)+raw / storage-root кэш, reorg Phase A deletes → Phase B puts, legacy-backfill по persisted-tip-индексу; S3-P12 sweep-trigger в конце save_state_engine: should_sweep(tip, pruning) → sweep после flush), chain_selector, consensus_manager; S3-P11 witness API: `build_witness_for_block` (replay `chain[..height]` вне лока) + `verify_incoming_block_with_witness` (parent по `previous_hash` → core `verify_block_stateless`); impl BlockchainView for BlockchainFacade (S2-P06); BlockchainFacade::open_local (standalone staging/test constructor, S2-P20)
├── network/          # mod.rs — re-export shim на strangecoin_net::{protocol, rate_limiter, sync, sync_engine} (S2-P06; других файлов больше нет)
├── api/              # UI-P03: in-process `InProcessWalletBackend` (impl `WalletBackend` over `BlockchainFacade`) — был пустым Stage-0 плейсхолдером; `WalletSession` + `SubmitHook` (реальный mining sender); `#![cfg(feature="ui")]`
├── gui/              # legacy `WalletApp` (fallback) + `strangler_migration.rs` (UI-P03: Phase3 default, реальный mining_tx, wallet backend, auth panel, History→TxDetail nav-seam)
├── cli/              # print_genesis_hash + parse_shadow_replay_args/shadow_replay (`sc shadow replay`, #[cfg(feature="net")], S2-P20) + devnet.rs (S4-core-P04: `start|mine|fork`, flags, standalone RPC-only process; #[cfg(feature="rpc")])
├── devnet_core.rs    # S4-core-P04: DEV mnemonic/paths, 10-account prefund block, timestamp = height × 1s, instant mine, snapshot fork (regtest only)
├── bin/sc.rs         # S4-core-P04: thin `sc` bin alias → run_async() (literal spec CLI form)
├── events.rs         # EventBus (crossbeam) + impl EventSink для SyncEngine (S2-P06)
├── mempool/          # RBF-capable mempool
├── (wallet.rs удалён в S4-res-P04)  # EOA-keystore + node identity теперь в crates/strangecoin-wallet/ (`legacy`, `node_identity`)
├── config.rs         # allow_grant_blocks flag, TOML config + peer tunables (peer_ban_threshold/max_connections/max_per_ip_range, S2-P12) + peer_scoring_* (S2-P17) + StorageConfig{path} (S3-P07: default ./data/rocksdb; S3-P08: `engine`-ключ и `StorageEngineKind` удалены — leftover `engine = ...` в старом config.toml игнорируется + warn в Config::load) + `[pruning]`/`[node] mode` (S3-P12: `PruningConfig` serde-таблица + `NodeConfig` вместо top-level `node_mode` (stale-warn), `Config::pruning_config()` = archival из node.mode) + Config::peer_manager_config() + `[acp]` (AcpConfig{escrow_contract} — валидация bech32 на network_id, AI-P03) + `rate_limit_per_type.acp_*`-ключи (spec §7) + `[explorer]` (S4-core-P05: `ExplorerConfig{enabled,http_port=8547,requests_per_minute,max_limit,scan_blocks,allowed_origins,cache_max_age_secs}` — opt-in, loopback-only, валидация портов/лимитов)
├── storage/          # S3-P07/S3-P08 monolith edge: mod.rs (Storage struct — один RocksDB-backend, ре-экспорт strangecoin-storage surface), codec.rs (value codecs: canonical block/tx, serde_json AccountState, BE scalars), migrations.rs удалён в S4-res-P04 (окно миграции закрыто: dev-dep/reader/example/feature удалены; fail-closed проверка `.leveldb` осталась с сообщением «convert via v3.0.x tooling») + acp_nonce.rs (MetaNonceStore — ACP nonce write-ahead/lazy dual-read over meta CF, AI-P03)
└── error.rs          # StrangecoinError (+Storage variant S3-P07; LeveldbError удалён в S3-P08) + lock ordering docs (DB-lock level removed per ADR-0024)
```

---

## Key Constraints (from ARCHITECT.md / ROADMAP.md / prompt-stage2.md)

- **Strangler**: core grows in `strangecoin-core`; network runtime in `strangecoin-net`; monolith remains working orchestrator
- **0 I/O in core**: no fs/net/tokio/leveldb in `crates/strangecoin-core/src`
- **Consensus changes** via SCIP + activation height (post mainnet freeze)
- **Canonical binary serialization** (blake3) — serde_json only for config/api/tooling (ABI JSON documents are tooling-side; calldata bytes through canonical ABI codec)
- **Grant blocks**: only with `allow_grant_blocks=true` (regtest / legacy migration)
- **wasmi pinned** `=2.0.0`; gas constants hardcoded (ADR-0014/0015) — post-freeze changes via SCIP only
- **Stage 2 network dependencies pinned** (см. §Stage 2 Pin Policy): `snow`, `ed25519-dalek =2.0`, `minisketch-rs`, `siphasher`, `hickory-resolver` — все через `=`, update via SCIP only
- **Stage 3 storage dependencies pinned** (см. §Stage 3 Pin Policy): `rocksdb = "=0.25.0"` (резолв S3-P04), `rusty-leveldb` удалён в S4-res-P04 (исторический pin `=4.0.0` S3-P08/BF-S3-P01), `lru = "=0.19.0"` (S3-P10) — data layout + crash-recovery semantics, update via SCIP only; BF-S3-P07 добавляет storage-local exact pins `thiserror = "=2.0.21"`, `tracing = "=0.1.41"`, `serde = "=1.0.229"`, `blake3 = "=1.8.7"`, `hex = "=0.4.3"` (резолв 2026-11-30 из существующего Cargo.lock, без upgrade)
- **BF-S3-P02 (post-tag)**: account-значения — canonical binary из `strangecoin-core` (`ACCOUNT_FORMAT_VERSION=2`), `SCHEMA_VERSION=2`, snapshot format v2; v1-БД конвертируется одним атомарным batch'ом на открытии (`src/storage/upgrade.rs`), serde_json удалён из `strangecoin-storage`. Изменения storage/snapshot — implementation detail (не consensus), после mainnet freeze — только через SCIP + activation height
- **Stage 2 protocol version**: HELLO `MIN_PROTO_VERSION = 2` (`crates/strangecoin-net/src/protocol/hello.rs`, S2-P10; Stage 1.5 = 1) — peers с version < 2 отвергаются; mismatched `network_id` → drop connection (инвариант #10); capabilities = bitfield, negotiation = `local & remote`. **S2-P19**: единый транспорт = Noise — plaintext `HELLO:<network_id>` кодек (`encode_hello`/`parse_hello`) и plaintext accept-путь монолита удалены; Stage 1.5 plaintext-клиенты несовместимы до тега `v2.0.0-stage2`
- **Stage 4 MCP (ADR-0029, AI-P02)**: root-фича `mcp` default-on; tool output — pure function of chain state (invariant #23 = ARCHITECT §19.5 нумерация, не путать с stage3 #23 schema guard); каждый JSON-RPC-ответ несёт Ed25519-подпись (`signature`+`signer`, node_id = blake3(signer), V-43 = ARCHITECT §19.6); stdio = единственный interop-путь для стандартных MCP-клиентов (HTTP+SSE завёрнут в Noise-XX-сессии, one-in-flight + отдельная SSE-сессия); `call_contract` — raw calldata/selector (ABI не персистится); `FEE_SC_PER_GAS = 0` до Stage 5 fee market; stdio-транспорт требует остановленного узла на том же `storage.path` (RocksDB exclusive) либо in-process HTTP

**Stage 2 IN-SCOPE** (это Stage 2 work, НЕ anti-goals — устраняет двусмысленность формулировки «Noise/Erlay Stage 2»):
- Noise Protocol Framework (handshake XX + ChaCha20-Poly1305 transport + Ed25519 auth) — S2-P07..S2-P09
- Gossip protocol (INV/GET_DATA/TX/BLOCK) — S2-P13
- Compact blocks BIP 152 — S2-P14
- Erlay reconciliation — S2-P15
- Peer discovery (seed IPs + DNSSEC + ADDR gossip) — S2-P11
- Peer scoring + rate limiting — S2-P16/S2-P17
- Deprecated v0.8.6 messages cleanup — S2-P18
- Async migration network workers — S2-P19
- Shadow network tooling (Stage 6 prep) — S2-P20

**Anti-goals Stage 2+** (явно отложено — `prompt-stage2.md` §7):
- RocksDB migration (LevelDB → RocksDB) — Stage 3
- Stateless validation witnesses (Verkle proofs) — Stage 3
- State pruning / expiry (EIP-4444 analog) — Stage 3
- Snapshot sync — Stage 3
- Block-STM (parallel execution) — Stage 3+
- Account Abstraction (ERC-4337) — Stage 5
- EIP-1559 dynamic base fee — Stage 5
- Threshold encryption mempool impl — Stage 5
- WIT/Wasm Component Model для ABI — Stage 4+
- K-framework формальная верификация WASM subset — Stage 6
- ZK-VM integration (RISC Zero / SP1) — Stage 6+ research
- BLS12-381 dependency + bls_aggregate precompile impl — Stage 7
- PoS migration (Casper FFG) — Stage 7
- SDK, devnet, indexer, explorer, JSON-RPC eth_*, faucet — Stage 4
- TLA+ формальная верификация network protocol — Stage 6 (residual risk зафиксирован в S2-P23)
- Multidimensional fees (EIP-7706 analog) — Stage 6+ research
- PBS (Proposer-Builder Separation) — Stage 6+ research
- Batch auctions — Stage 5+ опционально
- Inclusion lists (PoS-фаза) — Stage 7+
- Validator set rotation, slashing, staking rewards — Stage 7
- Metrics (Prometheus/OpenTelemetry), Docker images, systemd unit files — Stage 4
- HD wallets (BIP-39/44), hardware wallet support (Ledger) — Stage 4+
- Constructor fee burning, receipts prune, contract storage prune — Stage 3+ через SCIP

**22 invariants**: `docs/stage1.5/INVARIANTS_ENFORCED.md` (21 enforced + #20 fee-split deferred Stage 5). Stage 2 расширяет #16/#17/#22 (см. §Stage 2 Invariant Extensions).

---

## Lock Ordering (critical — see `src/error.rs`)

1. **blockchain** (via `BlockchainFacade`, internally `RwLock`) — outer, first
2. **peer_manager** (`RwLock` в `crates/strangecoin-net/src/peer/manager.rs` после S2-P12) — middle, second
3. **connection_pool** (`Mutex` в `crates/strangecoin-net/src/peer/pool.rs` после S2-P12) — inner-network, third
4. **wallet** (file-based keystore lock) — inner, last

**Никогда** не брать wallet lock holding blockchain write lock из другого call site. **Никогда** не брать `connection_pool.Mutex` holding `peer_manager.RwLock` write из network worker thread, который одновременно может дернуть `BlockchainFacade` для валидации блока — это создаёт deadlock. Если network worker должен валидировать блок — отпустить `peer_manager` lock до вызова `BlockchainFacade`.

---

## Stage 2 Pitfalls

Ловушки Stage 2, не очевидные из Stage 1.5:

| Pitfall | Решение |
|---------|---------|
| `snow` `HandshakeState` → `TransportState` переход не thread-safe — нужен в одном thread | Wrapper с явной ownership передачей; `Arc<Mutex<>>` только для `TransportState` после handshake завершения |
| `minisketch-rs` собирает C++ через cc-rs — Windows требует MSBuild + env vars | Documented в CI (`.github/workflows/ci.yml` matrix ubuntu-latest); локально — fallback на stub impl (S2-P15 explicitly allows stub с SCIP-gated full impl) |
| Ed25519 vs secp256k1: P2P использует Ed25519 (schnorr-like), wallet — secp256k1 (ECDSA). **Не путать ключи!** | Keystore segregates: `keystore/wallet/` (secp256k1) vs `keystore/node/` (Ed25519 long-term keypair, S2-P09) |
| `hickory-resolver` async-only — ломает sync-тесты Stage 1.5 | Wrapper `DnsResolver` с `Runtime::block_on` для sync API в tests; production — async через tokio runtime |
| `--no-default-features` после Stage 2 **не собирает net** — light node build сломается | Documented в S2-P05; Stage 4+ вводит `headless` feature для offline-tools mode (без net, с CLI tools) |
| `snow` version drift между macOS/Linux/Windows — разные binaries на разных платформах | CI matrix: ubuntu-latest только для fuzz; release pipeline собирает все 3 платформы через cross-rs (S2-P24) |
| `ed25519-dalek =2.0` API breaking vs 1.x — миграция требует rewriting всех signature call sites | S2-P09 единственный consumer; uses 2.0 API с первого дня; wallet (secp256k1) не затрагивается |
| Erlay minisketch field size GF(2^64) vs GF(2^32) — выбор влияет на bandwidth vs reconciliation cost | ADR-0021 (S2-P02) фиксирует GF(2^64) для capacity ≥10k txs; S2-P15 impl с явно documented trade-off |
| **Nonce-ordering при конкурентной отправке (S2-P19)**: Noise-транспорт монотонит nonce per direction — если encrypt (nonce++) и socket-write идут НЕ в одной критической секции, два конкурирующих отправителя могут записать кадр N+1 раньше N → decrypt на приёмнике падает | `Connection::send_payload` удерживает `Mutex<NoiseTransport>` через encrypt **и** write-loop; все ответы connection loop идут через тот же `send_payload`; два reader'а на один транспорт исключены (`take_read_half` — одноразовый claim) |
| **Erlay-автотрафик в короткоживущих сессиях (S2-P19)**: loop авто-шлёт reconciliation-sketch пирам с `Capability::Erlay` по `due_at` (первый tick immediate) — pull-driven сессия (sync dialer, raw Noise-клиент в тестах), читающая ровно один ответ, может получить sketch вместо HEADERS | sync-дайлер и raw-тестовые клиенты адvertise в HELLO **только** `Capability::Noise` — negotiated = local & remote не содержит Erlay → авто-sketch не шлётся |

---

## Forbidden Updates

**Мета-правило FBP10** из retro §8.1 (`prompt-stage2.md` §6.5):

- **НЕ добавлять** Stage 2 секции / промпты / трекеры в AGENTS.md, Changelog.md, README.md **до** соответствующего кодового коммита с артефактом.
- **«Stage 2 complete» объявление** — **только** через annotated tag `v2.0.0-stage2` (S2-P24), никогда через «ощущение завершённости».
- **Non-locally-verifiable факты** (CI runs, fuzz stats, cosign/slsa blob verify, release pipeline) — помечать как «не верифицировано + причина» (прецедент FBP08/FBP11), не молча опускать.
- **Все отклонения от первичной спеки** — фиксировать явно в разделе «Решение» каждого промпта (прецедент FBP03/FBP04/FBP05/FBP07).
- **AGENTS.md обновляется** инкрементально — см. «Последовательность внедрения» ниже.

**Последовательность внедрения** AGENTS.md updates (соблюдение FBP10):
1. После S2-P01 (ADR-0020 committed): добавить §Active Stage, §Stage 2 Dependency Map, §Stage 2 Pin Policy, §Stage 2 Determinism Checklist, ссылку на `analytics/prompt-stage2.md`. Артефакт `docs/ADR/0020-noise-protocol-framework.md` существует → легитимно.
2. После S2-P05 (crate scaffolding): обновить §Current Architecture — добавить `crates/strangecoin-net/` макет; обновить §Common Gotchas — добавить §Stage 2 Pitfalls.
3. После S2-P10 (HELLO): обновить §Key Constraints — `MIN_PROTO_VERSION=2` для Stage 2.
4. После S2-P24 (final tag): заменить «Stage 2 in progress» на «Stage 2 complete (tag `v2.0.0-stage2`)»; добавить в §Important Files: `docs/stage2/{STAGE2_SUMMARY,INVARIANTS_ENFORCED,THREAT_MODEL_STAGE2,RESIDUAL_RISKS_STAGE3_PLUS}.md`. ✅ Выполнено в S2-P24 (формулировка «pending S2-P24» опущена — тег создаётся в том же коммите; отклонение зафиксировано в `docs/stage2/STAGE2_SUMMARY.md` §6.6).

---

## Development Workflow

1. Stage 0 prompts: `analytics/prompt-stage0.md` (done, D01–D03)
2. Stage 1 prompts: `analytics/prompt-stage1.md` (done, S1-P01–S1-P22)
3. Stage 1.5 prompts: `analytics/prompt-stage1.5.md` (done, S1.5-P01–S1.5-P19; P12 gap closed 2026-10-18)
4. **Stage 2 prompts: `analytics/prompt-stage2.md`** (done, S2-P01–S2-P24, все 24 закрыты 2026-10-29; tag `v2.0.0-stage2` — Gate Stage 3/4 открыт)
5. **Stage 3 prompts: `analytics/prompt-stage3.md`** (done, S3-P01–S3-P15; все 15 закрыты 2026-11-16; tag `v3.0.0-stage3` — Gate Stage 4/5 открыт)
6. Each prompt: Windows host preamble (PATH, см. §Build & Test Commands) → **disk preflight `powershell -File scripts\dev\check-disk.ps1`** (abort <40 GB free / warn <100 GB; см. Common Gotcha «Disk budget») → implement → ровно команды из КГ промпта + `cargo test --workspace` → verify КГ (критерии готовности) → commit. НЕ расширять верификацию без запроса (release ≈30 мин, повторные полные прогоны ≈10–12 мин каждый — измерено на S2-P05)
7. **Do not commit unless explicitly asked**
8. **ADR before code** that changes architecture; Changelog only after artifacts exist (FBP10 rule, see §Forbidden Updates)
9. **§0 «Общий контекст» блок** из `prompt-stage2.md`/`prompt-stage3.md` — НЕ дублировать в каждом промпте; AGENTS.md уже содержит эквивалентную информацию (§Project Overview + §Active Stage + §Stage 3 Dependency Map + §Key Constraints). Промпты содержат только prompt-specific блок (Цель / Контекст / Задачи / Артефакты / КГ / Коммит) — экономия токенов (прецедент Stage 2: ~70K на 24 промпта).
10. Stage 4 (dev-experience: SDK, devnet, indexer, JSON-RPC eth_*, faucet) — стартует после тега `v3.0.0-stage3` (S3-P15); Stage 5+ (fee market, AA) — после Stage 4.

---

## Config & Secrets

- `config.toml` — non-secret config only
- **Never** put passwords/keys in config files
- Wallet password: env var `STRANGECOIN_WALLET_PASSWORD` or interactive prompt
- Keystore: `keystore/*.json` (encrypted PBKDF2+AES-GCM)
- **Ed25519 long-term node keypair** (Stage 2 S2-P09): `keystore/node/` subdirectory — separate from wallet keystore (`keystore/wallet/`). NEVER в config.toml.
- Genesis key residual: seed string is public until offline key replacement (see STAGE1_SUMMARY obligations, BUG-S1-015 ops gate)

---

## Database

- **RocksDB (default, S3-P07)** at `config.storage.path` (default `./data/rocksdb`, `config.toml` `[storage]`) — per-block/per-account схема `strangecoin-storage` (ADR-0024: 7 CF, `SCHEMA_VERSION=2` после BF-S3-P02); значения `state`/`state_history` — canonical binary `Account` (`strangecoin-core::encode_account`), контрактные слоты — raw bytes
- **One-shot v1→v2 rewrite account-значений (BF-S3-P02)**: `src/storage/upgrade.rs` (всегда включён, в отличие от feature-gated `migrations.rs`) — при открытии `Storage::open_rocks`/`sc snapshot export` legacy JSON-значения переписываются в binary и `meta.schema_version` становится 2 в том же атомарном batch; v1-файлы `.scsnap` отвергаются с «regenerate snapshot» (format v2)
- **LevelDB (transitional, до S3-P08)**: `storage.engine = "leveldb"` → legacy blob-схема по историческому `<exe_dir>/blockchain_db_{port}` (`storage.path` для leveldb игнорируется — ключ никогда не был wired); авто-миграция LevelDB→RocksDB — S3-P08
- **One-shot LevelDB→RocksDB (S3-P08, BF-S3-P01; окно закрыто S4-res-P04)**: `storage.engine`-ключ удалён из схемы конфига (leftover `engine = ...` в старых config.toml игнорируется + warn при `Config::load`); legacy-директория `<exe_dir>/blockchain_db_{port}` **не конвертируется автоматически** — оператор запускает v3.0.x tooling **до апгрейда на 4.0.0** (reader/example/feature удалены), после успеха legacy переименовывается в `blockchain_db_{port}.leveldb.bak` (rollback ADR-0008, никогда не удаляется); fail-closed: наличие legacy-директории при открытии узла = паника с сообщением «convert with v3.0.x tooling», legacy не тронут; `cargo tree -i rusty-leveldb` пуст; тест — `tests/legacy_leveldb_guard.rs`
- State cache rebuilt from chain on adoption (invariant #1); receipts/codes/total_work — derived, не персистятся

---

## Important Files to Know

| File | Purpose |
|------|---------|
| **`analytics/prompt-stage2.md`** | **Stage 2 task breakdown (S2-P01..S2-P24)** — закрытый backlog, 24 промпта с КГ |
| **`analytics/prompt-stage3.md`** | **Stage 3 task breakdown (S3-P01..S3-P15)** — закрытый backlog, 15 промптов с КГ (storage crate, stateless, pruning, snapshot) |
| `analytics/ROADMAP.md` | Этапный план — de-facto Stage 3 backlog (BACKLOG3.md не существует); см. «Этап 3 — Хранение и масштабируемость» |
| `analytics/ARCHITECT.md` (H1 «ARCHITECT3.md») | Целевая архитектура; см. §3.6 network/p2p, §4.2 sync, §5 инварианты, §6 угрозы, §10.4 strangler Stage 2, §13 headless, §14 network_id, §15 anti-goals, §17 PR-checklist |
| `analytics/prompt-stage1.5.md` | Stage 1.5 task breakdown (template/формат для Stage 2) |
| `analytics/bugfixes-stage1.5.md` | Stage 1.5 bugfix prompts (11/11 fixed, precondition для Stage 2) |
| `docs/stage1.5/STAGE1_5_SUMMARY.md` | Stage 1.5 DoD evidence + residual obligations §4 |
| `docs/stage1.5/INVARIANTS_ENFORCED.md` | 22 invariants, Stage 1.5 locations; Stage 2 расширил #16/#17/#22 → `docs/stage2/INVARIANTS_ENFORCED.md` (S2-P23) |
| `docs/stage1.5/THREAT_MODEL_STAGE1_5.md` | V-18/V-19/V-21 mitigations; Stage 2 extended V-1/V-2/V-14/V-15/V-17/V-24 (S2-P23) |
| `docs/stage1.5/RESIDUAL_RISKS_STAGE2_PLUS.md` | Stage 2+ residual risks (constructor gas burning Stage 5, receipts/contract prune Stage 3+ SCIP) |
| `docs/security/THREAT_MODEL.md` | STRIDE model v3.3 (Stage 0/1/1.5/2/3 vectors); Stage 2 mitigations — S2-P23, Stage 3 — V-43..V-47 в S3-P14 |
| `docs/spec/consensus.tla` | TLA+ baseline (35,207 states PASS, 10 invariants incl. ReceiptsRootMatch); Stage 2 НЕ расширяет TLA+ для network (residual risk) |
| `docs/ADR/0012..0015` | Stage 1.5 architecture decisions (wasmi, JSON ABI, gas, precompiles) |
| `docs/ADR/0016-receipts-root-in-block-header.md` | **Занятый ADR-0016 слот** (Stage 1.5 FBP07) — Stage 2 ADRs переименованы на 0020..0023 (см. §Stage 2 DoD Quick Reference критерий 11) |
| `docs/ADR/0020-noise-protocol-framework.md` | **S2-P01 done** — Noise Framework (XX handshake, snow crate) |
| `docs/ADR/0021-erlay-integration.md` | **S2-P02 done** — Erlay (mincut reconciliation + fallback) |
| `docs/ADR/0022-peer-scoring-algorithm.md` | **S2-P03 done** — peer scoring (weighted sum, ban state machine) |
| `docs/ADR/0023-rate-limiting-strategy.md` | **S2-P04 done** — rate limiting (token bucket per peer, ban on exceed) |
| `docs/ADR/0024-storage-schema-and-engine.md` | **S3-P01 done** — storage schema (7 CF, versioning, per-block keys) + StorageEngine trait, аменда ADR-0008; Amendments B (indexer), C (UI-P02), D (S4-res-P02 v1 wire), **E (S4-res-P03 witness v2 / stateless VM)** |
| `tests/stateless_vm_differential.rs` / `tests/stateless_light_client.rs` | **S4-res-P03 done** — full-vs-stateless differential corpus + contract-block witness v2 e2e (wire negotiation, tamper, gas) |
| `docs/ADR/0025-state-pruning-strategy.md` | **S3-P02 done** — state pruning height-window + archival mode, SCIP-path для expiry/receipts |
| `docs/ADR/0026-snapshot-sync-format.md` | **S3-P03 done** — snapshot sync format (commitment-verified, file-based) |
| `docs/ADR/0029-mcp-server.md` | **AI-P02 + S5-mcp-P01/P02 done** — MCP server (11 tools, 7 resources, stdio + HTTP+SSE + opt-in 2025-03-26 streamable HTTP, Noise-XX auth, signed responses); Accepted + 16 implementation amendments (Am.16 = spec-upgrade decision matrix) |
| `docs/ADR/0030-acp-agent-communication-protocol.md` | **AI-P03 + AI-P08 done** — ACP (4 wire messages over Noise, escrow #24, replay #25, EscrowVault, rate-limit/scoring reuse); Accepted + 14 implementation amendments + Amendment A (real settlement, lifecycle state machine, height timeout, `refund_timeout`, devnet predeploy FBP) |
| `docs/spec/acp_messages.md` | **AI-P03 done** — ACP wire spec (schemas, flow diagrams, escrow verification, replay, rate limit, EscrowVault ABI); Implemented v1.1 (§11.1 test statuses + §11.2 implementation notes) |
| `docs/spec/mcp_server.md` | **S5-mcp-P02 done** — MCP wire spec v1.4 (tool schemas, transports incl. opt-in streamable HTTP §4.3, fee/UserOp/escrow subscriptions §2.7, determinism, signing, lifecycle, §9.1 mcp-cli setup, §11 implementation notes) |
| `docs/spec/rpc_api.md` | **S4-core-P01 done** — JSON-RPC 2.0 `eth_*`/`sc_*` surface (methods, errors, limits, determinism, `[rpc]` config, §11 FBP) |
| `docs/spec/sdk.md` | **S4-core-P03 done** — `cargo-strangecoin` SDK/tooling (RPC coverage, wallet/signer, contract factory, ABI macro+codegen, devnet_core, CLI, §10 FBP) |
| `docs/spec/devnet.md` | **S4-core-P04 done** — local devnet CLI (`start`/`mine`/`fork`), 10 prefunded DEV accounts, instant mining policy, commitment-verified regtest-only fork, FBP list §7 + evidence §8 |
| `docs/spec/faucet.md` | **S4-core-P06 done** — testnet faucet service (dedicated HD hot wallet, UTC-day per-IP/per-address quotas, server-side captcha, `POST /fund`/`GET /status`, `fund-agent` JSONL); FBPs §6 + evidence §7 |
| `docs/spec/metrics.md` | **S4-core-P08 done** — opt-in `[metrics]` + Prometheus `/metrics` series, EventBus counters, honest `*_available` markers, opt-in OTel bridge (FBP §5), `tools/metrics/dashboard.json` |
| `docs/ADR/0036-web-ui-stack.md` | **S4-ui-P01/P02/P03 done** — web UI stack (SolidJS + Vite + TS), npm pin policy, honesty/FBP decisions; Amendment A (shared web-kit, noble pins), Amendment B (mdBook docs generator + one Pages deploy + captcha seam); gate before web code |
| `analytics/prompt-stage5.md` | **Stage 5 backlog** (16 промптов: S5-core-P01..P07, S5-mcp-P01..P02, S5-acp-P01..P02, S5-ui-P01..P03, S5-VER-P01..P02); precondition `v4.0.0-stage4`; amendment-first gate §3 #2; SCIP-0003..0006 (AA — 0006, FBP ADR-0037) |
| `docs/ADR/0037-scip-signaling-and-activation-registry.md` | **S5-core-P01 design accepted** — on-chain signaling (`scip_signals` в header, FORMAT_VERSION 7→8), 2016-block windows, ≥75% cumulative work, frozen closed windows, `activation_height = close + 2016`, монотонный registry, SCIP-0003..0006 drafts; отдельный коммит ДО кода (BF-S4-P09) |
| `docs/SCIP/scip-0003-eip1559-activation.md` / `scip-0004-tail-emission-activation.md` / `scip-0005-threshold-mempool.md` / `scip-0006-aa-activation.md` | **S5-core-P01 design** — Draft-заготовки активаций Stage 5 (slot 0002 занят state_root SCIP — FBP в ADR-0037); SCIP-0006 finalized by P05 (consensus_version 5, EntryPoint `0x08`) |
| `docs/ADR/0041-account-abstraction.md` | **S5-core-P05 design accepted** — UserOp codec v1 (separate from `FORMAT_VERSION`), precompile `0x08` + bounded staticcall, `MempoolTrait` + isolated pool, opt-in bundler; committed before code (amendment-first gate §3 #2) |
| `docs/ADR/0042-staking-infrastructure-placeholder.md` / `docs/SCIP/scip-0007-staking-activation.md` | **S5-core-P07 design accepted** — `ValidatorDeposit` tag 5, `FORMAT_VERSION` 10→11, SCIP-7 `(7,6)`, `stake/` synthetic accounts in the existing SMT root (#19), min 1000 SC / max 5%, `pos_active:false` RPC, Stage 7 anti-goals + numbering FBP; committed before code (`c664406`, amendment-first gate §3 #2) |
| `docs/stage5/{INVARIANTS_ENFORCED,THREAT_MODEL_STAGE5,RESIDUAL_RISKS_STAGE6_PLUS}.md` | **S5-core-P05/P07 deltas** — candidate invariants #32 (UserOp pool isolation) / #33 (paymaster solvency), V-62 bundler censorship, #19 staking-ledger root evidence + Stage 7 PoS residuals; full Stage 5 audit by S5-VER-P01 |
| `docs/spec/ui_web.md` | **S4-ui-P01 done** — 6-page explorer SPA contract, API-URL config, i18n/a11y gates, evidence + FBP §9; `tools/explorer/web/README.md` runbook |
| `docs/spec/agent_console.md` | **S4-ui-P02 done** — 5-page agent console contract (activity/ACP inspector/escrow/playground/MCP), real-data policy, determinism/a11y/i18n gates, evidence + FBP §6; `tools/agent-console/README.md` runbook |
| `docs/spec/faucet_web.md` | **S4-ui-P03 done** — faucet SPA contract: runtime config sidecar, stable error-code → human message map, captcha seam, pending tx honesty, determinism/a11y/i18n, FBP §8 |
| `docs/spec/docs_site.md` | **S4-ui-P03 done** — generated docs-site contract v1.1 (ADR-0036 Amendment D): landing at `/`, docs at `/docs/`, source map, deterministic generator CLI, link/snippet/landing gates, one Pages artifact, partial ru/zh scope, FBP §8 |
| `docs-site/` | **S4-ui-P03 done + ADR-0036 Amendment D** — mdBook 0.4.52 site generator (`generate.py` stdlib, `check_links.py`, `check_snippets.py`, `book.toml`, README) + static landing (`landing/index.html`, `landing.css`, `landing.js`, `favicon.svg`, `robots.txt`, `sitemap.xml`, `check_landing.py`); output `src/`/`book/` gitignored; EN primary + partial ru/zh quickstarts; `assets/social-preview.png` real 1280×640 OG image |
| `tools/faucet/web/` | **S4-ui-P03 done** — third SPA (SolidJS + Vite, exact pins inherited), `faucet-config.json`, human-readable errors, captcha seam, txid + explorer deep link, 16 vitest tests, axe 0 critical; runbook in README |
| `tests/faucet_explorer_e2e.rs` / `tests/docs_quickstart_smoke.rs` | **S4-ui-P03 done** — in-process devnet → RPC + explorer + faucet (funded txid visible, `height: null`, 429 on second fund) and cookbook `mcp.json` spawned against a real devnet MCP stdio process (7 catalog tools) |
| `tools/devnet/` | **S4-core-P04 done** — runbook, `curl-examples.sh`, illustrative `docker-compose.yml` (не верифицирован локально) |
| `docs/spec/explorer_api.yaml` | **S4-core-P05 done** — OpenAPI 3.0.3 контракт `/api/v1/*` + CI-чек синхронизации с `explorer::ROUTES` |
| `docs/spec/explorer_api.md` | **S4-core-P05 done** — read-only REST spec, детерминизм, `[explorer]` конфиг, FBP §6 (нет P07 → адресный скан, tip-only логи, ABI unavailable) |
| `tools/explorer/backend/` | **S4-core-P05 done** — operator runbook + `curl-examples.sh` |
| `docs/stage2/STAGE2_SUMMARY.md` | **S2-P24 done** — 12 DoD критериев с evidence + residual obligations + release section |
| `docs/stage2/INVARIANTS_ENFORCED.md` | **S2-P23 done** — 22/22 Stage 2 (3 extensions: #16/#17/#22) |
| `docs/stage2/THREAT_MODEL_STAGE2.md` | **S2-P23 done** — V-1/V-2/V-14/V-15/V-17/V-24 mitigations |
| `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` | **S2-P23 done** — Stage 3+ residual risks + attack surface |
| `docs/stage3/STAGE3_SUMMARY.md` | **S3-P15 done** — Stage 3 DoD: 11 критериев + evidence + residual obligations + release |
| `docs/stage3/TAG_RESOLUTION.md` | **BF-S3-P06 done** — вариант B: фактический target `v3.0.0-stage3` = `23f4641`, список 37 коммитов, амнистия гейта §8.3 #1 |
| `docs/stage3/INVARIANTS_ENFORCED.md` | **S3-P14 done** — 26/26 Stage 3 (22 baseline + #23..#26) |
| `docs/stage3/THREAT_MODEL_STAGE3.md` | **S3-P14 done** — V-43..V-47 (snapshot/witness/crash/pruning) |
| `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` | **S3-P14 done** — Stage 4+ residuals + SCIP-gated carry-over |
| `crates/strangecoin-storage/src/lib.rs` | Storage crate entry (S3-P04 scaffolding; S3-P05 schema, S3-P06 rocks, S3-P12 pruning, S3-P13 snapshot) |
| `crates/strangecoin-mcp/src/lib.rs` | MCP server entry (AI-P02: McpBackend trait, McpServer dispatch, signed envelope; `stdio`/`http-sse` transports, `determinism-fuzz` suite) |
| `crates/strangecoin-ui/src/backend.rs` | **UI-P03 done** — `WalletBackend` seam (eth_* shapes) + `TxRecord`/`ContractRecord`/`WalletError` + `MockWalletBackend`; `estimate_fee=0`, `submit_batch` fail-closed |
| `src/api/mod.rs` | **UI-P03 done** — in-process `InProcessWalletBackend` over `BlockchainFacade` (was empty Stage-0 placeholder); `WalletSession` + `SubmitHook`; gated `feature = "ui"` |
| `docs/ADR/0031-professional-ui-replacement.md` | **UI-P01/02/03 + S4-ui-P02 done** — ADR-0031 Accepted + Amendments A (eframe pin), B (pure-Rust WCAG gate), C (WalletBackend seam / fee=0 / batch fail-closed / Phase3 default), F (web agent console + shared web kit) |
| `crates/strangecoin-vm-wasm/src/lib.rs` | WasmiExecutor (runtime entry point) |
| `crates/strangecoin-core/src/abi/` | JSON ABI codec (encode/decode/selector) |
| `crates/strangecoin-net/src/lib.rs` | Network crate entry point (S2-P05 scaffolding; S2-P06 мигрировал protocol/rate_limiter/sync/sync_engine; AI-P03 `pub mod acp` + re-exports под feature `acp`) |
| `genesis.json` | Genesis block definition |

---

## Common Gotchas

- **Windows paths**: Use `C:\projects\strangecoin` not `/c/projects/strangecoin`
- **PowerShell**: Use `;` not `&&` for command chaining
- **dlltool / windows-gnu raw-dylib**: host toolchain `x86_64-pc-windows-gnu` не содержит `as.exe` в self-contained, а `dlltool` из rustup-тулчейна не может запустить `as` (CreateProcess падает из-за кириллического профиля `C:\Users\ЗС`). Рабочее решение — **Windows host preamble** в §Build & Test Commands (`C:\msys64\mingw64\bin` первым в PATH того же вызова, что и cargo). НЕ добавлять `target/dlltool-shim` (закрытый as.exe ломает cc-rs: gcc exit 1 без stderr); НЕ выставлять `CC_*`/`AR_*` env-vars (инвалидация всех C-build fingerprints). CI (ubuntu) не затронут
- **Параллельная линковка тест-бинарей падает (S3-P08)**: `cargo test -p strangecoin` на дефолтном параллелизме (≈45 test- exe линкуются разом) даёт `error: linking with gcc failed: exit code: 1` **без stderr от gcc** (наблюдение 2026-11-08, 2 прогона подряд; оба — в сессии, где харнесс убил процесс на ~5-м мин: часть link-ошибок — вероятно, убитые посреди линковки gcc). Лечение проверено: длинные тест-циклы — detached `Start-Process cmd /c "cargo ... > target\x.log 2>&1"` + ограничение `-j 2` → `--no-run` всех ~45 exe зелёный; одиночный `--test <name>` в пределах лимита харнесса тоже зелёный
- **fmt drift (закрыт [S2-P05] style-коммитом)**: до S2-P05 repo-wide `cargo fmt --all -- --check` давал ~300 pre-existing diff'ов (~80 файлов core+src+tests) — дрейф накопился ранее и не был от правок промпта. Закрыто: `cargo fmt --all` принят rustfmt 1.9.0 (gnu), 1.10.0 (= CI stable канал, msvc-тулчейн) и nightly — 0 diff каждым. Если дрейф появится снова (смена rustfmt-канала) — повторить `cargo fmt --all` отдельным style-коммитом; сверять только тронутые файлы (`cargo fmt -p <crate> -- --check`), полный fmt-прогон секунды. CI beta-канал и статус CI-джоб локально **неверифицируемы** (нет `gh` CLI на хосте). **Ловушка (S3-P06)**: `rustfmt <crate>/src/lib.rs` рекурсивно форматирует все объявленные `mod`-файлы — точечный fmt lib.rs молча утаскивает pre-existing дрейф соседнего файла (engine.rs, 2 ханка, отложенные S3-P05) в свой diff; guard = после fmt смотреть `git diff --stat`, откатывать чужие файлы (`git checkout -- <file>`) и пере-применять только свою правку, а остаточный дрейф читать через `cargo fmt -p <crate> -- --check` (оставшиеся ханки = чужой дрейф, вне scope)
- **Пайплайн-обрыв в PowerShell**: `cargo test ... | Select-String ... | Select-Object -First N` убивает cargo после N совпадений (exit -1, тесты не дорабатывают). Полный прогон: перенаправлять в файл (`... | Out-File target\test.log`) и фильтровать файл после завершения
- **Disk budget / ENOSPC (инцидент 2026-11-18)**: `target/` вырос до **615 GB / 319 973 файлов** (deps 510 + incremental 54 + build 27.6 + examples 17.8), C: ушёл в 0 free → ENOSPC оборвал промпт opencode (snapshot/git-gc упали с «Out of diskspace»). Причина — кумулятивная: churn fingerprint'ов (смены linker/sysroot/CARGO_HOME, см. windows-gnu linking) складывает старые поколения хешированных артефактов в `debug/deps` (cargo сам их не удаляет) × многократные релинки ≈45 test-exe × cold-циклы rocksdb C++. **Правила**: (1) перед длинным cargo test/check-циклом — `powershell -File scripts\dev\check-disk.ps1` (warn <100 GB, abort <40 GB; Development Workflow шаг 6); (2) после ≥2 смен env-fingerprint или при warn — `scripts\dev\prune-target.ps1 -Light` (incremental/логи/fuzz-typecheck, ~55 GB), размер — `-Report`; (3) `cargo clean` (`prune-target.ps1 -Full`) только сознательно — следующая сборка = полный cold cycle; (4) `[profile.dev] incremental = false` в Cargo.toml закрыл 54-GB-рост incremental-кэшей. Пороги/budget фиксируются в скриптах, не здесь
- **Долгие команды убивает харнесс (наблюдение, S2-P08)**: любая команда с выводом в shell-pipe живёт ~5 мин и гибнет с `ChildProcess.kill` (даже при большем timeout-параметре; `| Out-File` — тоже pipe на стороне PS). Нативная запись в файл через `cmd /c "cargo ... > target\x.log 2>&1"` (дескриптор stdout = файл, не pipe) переживает и 5+ мин — verified на `cargo test -p strangecoin-core --lib` (303 s, exit 0). `cargo test --workspace` целиком (~10–12 мин) через pipe не проходит — гонять чанками (`-p <crate>`, отдельные `--test <name>`) с `cmd /c "... > log"`, результаты собирать grep'ом по логам после каждой команды. **Для 30+ мин циклов (rocksdb C++, S3-P04)** — detached-запуск `Start-Process cmd /c '<цепочка> > log 2>&1'` + поллинг лога/процессов короткими вызовами: харнесс даже поллинг-цикл убивает на ~5 мин, detached-процесс переживает
- **Stage-теги иммутабельны (BF-S3-P05)**: relocate/retag уже зафиксированного stage-тега (`v3.0.0-stage3` был перетагирован 2026-11-19 → `23f4641`, original target `89dd756`, причина — macOS/objc2 + build-step condition; детали — `docs/release-retag-v3.0.0-stage3.md` и `docs/stage3/STAGE3_SUMMARY.md` §7.1). Правило на будущее: hotfix — только **новым** тегом (`v3.0.1`/`v3.0.4`), не перемещением старого; `release.yml` теперь имеет `preflight`-guard (peeled-SHA тега на origin против целевого commit) с явным `workflow_dispatch → allow_retag=true` как единственным осознанным исключением. `matrix.allow_failure:true` без `continue-on-error` на job — инертно: для толерантности macOS-ячейки добавлен `continue-on-error: ${{ matrix.allow_failure || false }}`. Последний v3 release-run #14 (`44571036571`) — failure на `Sign artifacts`; GitHub Release содержит только SLSA provenance — не считать v3 release полным без зелёного повторного прогона. Итоговая гигиена тега (BF-S3-P06, вариант B): тег **остаётся** на `23f4641`, утечка Stage 4-кода и гейт §8.3 #1 амнистированы — `docs/stage3/TAG_RESOLUTION.md`; локальный тег-объект `72015bc…` устарел, авторитетный target — origin (`a653a0d…` → `23f4641`)
- **libclang для bindgen (S3-P04)**: `librocksdb-sys` (rocksdb) и vendored minisketch-rs гоняют bindgen на каждой сборке — нужен libclang.dll **и** builtin-заголовки clang (`stdbool.h` — resource dir). На msys64-хосте: `pacman -S mingw-w64-x86_64-clang-libs mingw-w64-x86_64-clang` (libclang.dll в `mingw64/bin`, headers в `mingw64/lib/clang/23/include`); libclang находится через PATH-прецамбулу. Без пакетов: `fatal error: 'stdbool.h' file not found` в build-script librocksdb-sys
- **windows-gnu linking Stage 3 (S3-P04)**: default `rust-lld` НЕ линкует rocksdb-стек — GCC16-объекты msys64 тянут `std::__get_once_callable`/`nanosleep64`/`__imp_*`, которых нет в self-contained `libstdc++.a`/`libpthread.a`, а подмешивание msys64-архивов к self-contained `crt2.o` роняет C++ static init (AV на старте тестов). Решение — **линк через gcc (единый GCC16-мир)** в **локальном `.cargo/config.toml`** (`.cargo/` в .gitignore — файл НЕ коммитится, каждый хост настраивает сам): `linker = "gcc"` + `rustflags = ["--sysroot", "C:\\rt\\toolchain"]`, где junction `mklink /J C:\rt\toolchain "%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu"` обязателен для не-ASCII профилей (`C:\Users\ЗС`) — GNU ld открывает input-пути как ANSI и не видит кириллический sysroot («cannot find ...libtest-*.rlib»; файл при этом существует). Пере-создавать junction после `rustup update`. Линкер/`--sysroot`/rustflags входят в fingerprint — **каждая смена = полный цикл librocksdb-sys C++ (~30 мин) на каждый режим (test, check)**: менять конфиг один раз, не итерировать. Linux CI не затронут (секция `[target.x86_64-pc-windows-gnu]` там inert)
- **minisketch-rs vendored (S3-P04)**: registry `minisketch-rs =0.1.9` (bindgen 0.49 → clang-sys 0.28) конфликтует с librocksdb-sys (bindgen 0.72 → clang-sys 1.9.1) по `links = "clang"` — cargo допускает одного провайдера; заменён через `[patch.crates-io]` на `vendor/minisketch-rs` (2 строки диффа vs upstream, см. `vendor/README.md`); default-OFF, в --workspace не собирается
- **GUI**: feature `gui` is defined; default-on после S2-P05 (по спеке промпта; headless-режим — `-- --headless` runtime-флаг)
- **Strangler closeout (UI-P05)**: `gui::WalletApp` / `MigrationPhase` удалены; `src/gui/` — `GuiApp` + `StranglerLauncher` (auth gate, event receiver, backend wiring), бизнес-логика всех 5 экранов — в `crates/strangecoin-ui/`. Отклонение от буквального `GuiApp → strangecoin_ui::App` (§8.2) зафиксировано в ADR-0031 Amendment E: standalone `App` mock-only и не принимает адаптеры, delegation потеряла бы реальные данные. eframe/egui upgrade требует ADR amendment; MCP spec version закреплёна на 2024-11-05 (`docs/spec/mcp_server.md`); bip32/bip39 пины зарезолвлены в S4-core-P02 (`=0.5.3` / `=2.2.2`, ADR-0028 Amendment A), AI-P05 их не переопределяет.
- **cargo-fuzz**: not runnable on this Windows host — use `cargo run --example canonical_decode_soak`; coverage-guided runs live in CI jobs `fuzz-canonical-decode` + Stage 1.5 VM targets + Stage 2 network targets (push/PR)
- **tracing only** (no println!) — структура: `tracing::info!(target = "net::noise", peer_id = %id, "handshake completed")`
- **Network test isolation**: `NETWORK_TEST_LOCK` + `network.json` next to test exe
- **vm-wasm feature**: default-on; light nodes build with `--no-default-features` (no VM, Create/Call txs rejected as `UnsupportedTxType`)
- **net feature** (после S2-P05): default-on; `--no-default-features` **НЕ поддерживается на Stage 2** (без net узел не может P2P). Stage 4+ введёт `headless` feature для offline-tools mode
- **ABI golden vectors**: `tests/abi_roundtrip.rs` pins selector bytes and wire offsets — changing them is a wire-format break
- **snow `HandshakeState` → `TransportState`**: переход не thread-safe — см. §Stage 2 Pitfalls
- **minisketch-rs C++ bindings**: Windows требует MSBuild; локально — stub impl (см. §Stage 2 Pitfalls)
- **Ed25519 vs secp256k1**: P2P использует Ed25519, wallet — secp256k1. Keystore segregates `keystore/node/` vs `keystore/wallet/` (см. §Stage 2 Pitfalls)
- **Network errors — `NetError`, не `StrangecoinError` (S2-P06)**: мигрированные `protocol`/`rate_limiter`/`sync` возвращают `NetError`; маппинг: `SizeLimitExceeded`→`Protocol`, `IoError`→`Transport`, `InvalidHelloMessage`→`Protocol`, `PeerBanned`→`RateLimit`, `InvalidBlock`→`Protocol`. Побочный эффект: префикс категории в лог-строке («size limit exceeded: X» → «protocol error: size limit exceeded: X») — ни один тест на это не ассертит
- **Shim `src/network/mod.rs`**: формула из спеки промпта `pub use strangecoin_net::{mod::*, …}` невалидна (`mod` — keyword); рабочая форма `pub use strangecoin_net::{protocol, rate_limiter, sync, sync_engine}` + item-re-export `RateLimiter`/`MessageClass`. `src/network/` больше не содержит файлов кроме `mod.rs`
- **`Arc::clone(&x)` не коэрсится в `Arc<dyn Trait>`** (вложенная coercion через `&Arc<T>` не проходит): в позиции аргумента передавайте `x.clone()` — unsized coercion применяется к owned value (см. `sync_engine::spawn` в `src/lib.rs`)
- **BF-S3-P01 — `secp256k1` feature `rand-std`**: root-деп включает `rand-std` (не bare `rand`): после вывода `rusty-leveldb` из default-графа больше никто не подтягивает `rand/std` (getrandom), и `secp256k1::rand::rngs::OsRng` в key-material путях (`strangecoin-wallet` / `test_support`) перестаёт компилироваться (`no OsRng in rngs`). S4-res-P04 удалил LevelDB dev-dep полностью, но feature сохранён. Feature-изменение, не смена версии — pin `0.29` и pin-политика не затрагиваются
- **wasmi tail-call dispatch vs ASAN (fuzz)**: на x86_64 release wasmi `=2.0.0` `build.rs` выбирает tail-call backend, который держится на LLVM sibling-call optimization; libFuzzer `AddressSanitizer` эту оптимизацию отключает, и каждый opcode становится реальным рекурсивным вызовом → `stack-overflow` на длинных/бесконечных циклах (`gas_metering`, `differential_wasmi_vs_wasmtime`). Лечение: в `fuzz/Cargo.toml` у `wasmi` включён `features = ["portable-dispatch"]` (итеративный backend, только fuzz-сборка)
- **Miri ограничения**: `cargo miri test` не исполняет FFI/JIT. Nightly гоняет консервативный Miri-safe subset (`vm-wasm --test basic_execution --test contract_storage` + `storage --lib`); не включать `tests/differential.rs` (wasmtime JIT), `tests/gas_metering.rs` (50 ms wall-clock assert + 9-значный цикл), `host_functions`/`precompiles`/`reentrancy_and_limits` (secp256k1/bls FFI) и storage integration-тесты (RocksDB FFI + `std::process`)

---

## PR / Commit Conventions

- **No commits without explicit user request**
- **Commit format**: `[S2-PNN] <area>: <short description>` — где `NN` = 01..24 (zero-padded), `area` = `noise` / `peer` / `gossip` / `rate-limit` / `scoring` / `cleanup` / `async` / `shadow` / `fuzz` / `tests` / `invariants` / `release`. Примеры: `[S2-P07] noise: snow handshake XX state machine`, `[S2-P22] tests: net integration end-to-end`, `[S2-P24] release: stage2 dod verification + tag v2.0.0-stage2`
- **Commits/push** as **Reider85 <reider85@users.noreply.github.com>** (remote: `github.com/Reider85/strangecoin`); verify `git config user.name`/`user.email` before committing
- **ADRs written BEFORE code changes** (S2-P01..S2-P04 — все 4 ADR до S2-P05)
- **Each prompt = one logical change set**; prompt ID in commit message (format выше)
- **AGENTS.md / Changelog.md / README.md updates** — **только в том же коммите**, где уже существует соответствующий артефакт (правило FBP10 из retro §8.1, см. §Forbidden Updates)
- **Annotated tag** `v2.0.0-stage2` — строго после прохождения всех КГ S2-P24; формат сообщения см. в `prompt-stage2.md` S2-P24 строки 1424–1449
