# Stage 4 Invariants Enforced (S4-VER-P01 regression audit)

**Document**: `docs/stage4/INVARIANTS_ENFORCED.md`
**Status**: Complete ✅
**Date**: 2026-12-08 (S4-VER-P01)
**Prompt**: S4-VER-P01 — Regression 26 инвариантов + threat model v4.0 + residual risks Stage 5+ (`analytics/prompt-stage4.md`)
**Supersedes (for Stage 4 status)**: `docs/stage3/INVARIANTS_ENFORCED.md` (26/26 на теге `v3.0.0-stage3`, re-audit S3-P14)

**Нумерация**: baseline 1:1 с `analytics/ARCHITECT.md` (H1 «ARCHITECT3.md») §5 (22 инварианта); **#23–#26** введены `analytics/prompt-stage3.md` S3-P14 (Stage 3 storage-расширения); **#27–#30 введены `analytics/prompt-stage4.md` S4-VER-P01** (Stage 4 dev-experience/AI surface) → итого 30.
**Stage 0 baseline**: `docs/stage0/INVARIANTS_ENFORCED.md`.
**Stage 1 baseline**: `docs/stage1/INVARIANTS_ENFORCED.md`.
**Stage 1.5 baseline**: `docs/stage1.5/INVARIANTS_ENFORCED.md`.
**Stage 2 baseline**: `docs/stage2/INVARIANTS_ENFORCED.md`.
**Stage 3 baseline**: `docs/stage3/INVARIANTS_ENFORCED.md` (26/26; колонки Stage 0–3 ниже сохранены как историческая справка).

## Status Summary

| Status | Count | Invariants |
|--------|-------|------------|
| ✅ Enforced | 30 | 1-30 |
| 🟡 Residual (enforced with known gaps) | 0 | — |

**S4-VER-P01 regression audit (2026-12-08): 30/30 enforced — no regressions**
после закрытия всех Stage 4 треков (S4-core-P01..P08, AI-P05..AI-P09,
S4-ui-P01..P04, S4-res-P01..P04): production JSON-RPC `eth_*`/`sc_*` +
WS, HD wallet + SDK/devnet, explorer/indexer, faucet, MCP hardening,
реальный ACP settlement, web SPA (explorer/agent console/faucet) +
design system, wire snapshot/witness и ops-пакетирование.

**Расширение coverage (Stage 4):**
- **#27 RPC write fail-closed** — новый: узел не хранит ключи и не подписывает
  `eth_sendTransaction` по умолчанию (`agent_signer = "none"`) → typed
  `-32040 SigningNotSupported`; все stub'ы — typed `-32601`, запись в
  explorer REST — 405. Evidence: `tests/rpc_send_raw.rs::node_signing_is_honestly_unsupported`,
  `tests/agent_rpc.rs::keyless_node_fails_closed_and_stubs_stay_typed`,
  `src/config.rs::default_rpc_agent_signer:163`.
- **#28 MCP determinism** — новый: все tool/resource output — pure function
  chain-состояния; N=3 узла дают byte-identical ответы, Ed25519-подпись
  канонического JSON (`Value` → `BTreeMap`), EventBus-кадры ≤64,
  пагинация/token bucket детерминированы. Evidence:
  `tests/mcp_server.rs::mcp_determinism_3_nodes`,
  `crates/strangecoin-mcp/tests/determinism.rs` (2),
  `fuzz/fuzz_targets/mcp_determinism.rs` (11 arms).
- **#29 ACP replay/escrow linkage** — новый: write-ahead nonce (#25) и
  escrow-верификация (#24) на всех путях — direct `AcpHandler`, live
  `agent_*` relay (:9002) и JSON-RPC relay (:8545) дают идентичный on-chain
  settlement; height-only timeout. Evidence: `tests/acp_messages.rs::acp_replay_rejected`,
  `tests/agent_acp_relay.rs::direct_and_relay_paths_yield_identical_on_chain_settlement`,
  `tests/acp_settlement.rs::timeout_is_height_based_and_auto_refunds_once`.
- **#30 indexer reorg-consistency** — новый: EventBus-инжест идемпотентен,
  reorg — Phase A delete→Phase B put одним atomic batch, курсор/высота
  детерминированы, `INDEXER_FORMAT_VERSION=2` fail-closed. Evidence:
  `tests/indexer.rs::reorg_rolls_back_superseded_tail_then_reindexes`,
  `crates/strangecoin-indexer/src/service.rs::{index_block:202,reorg:413}`.

**Расширение baseline (Stage 4):**
- **#1** — extension: derived-слои Stage 4 (indexer/GraphQL, explorer, agent
  activity) пересобираются из EventBus/chain, а не из БД как источника истины;
  `bootstrap`/`reindex` идемпотентны (`tests/indexer.rs::event_bus_indexing_is_idempotent_and_graphql_is_deterministic`).
- **#7** — extension: новые границы ввода — `MAX_RAW_TX_BYTES`, batch ≤64,
  `max_connections`, `MAX_ACP_RELAY_BYTES`, caps MCP/WS — проверка до аллокации.
- **#9** — extension: wallet-код вынесен в `crates/strangecoin-wallet/`
  (S4-res-P04), agent-подпись — opt-in `node_seed`, default `none`; keystore
  остаётся зашифрованным, секреты не попадают в config/логи.
- **#10/#11/#12/#13** — extension: chain_id/nonce/txid/mempool-правила
  сохраняются на RPC/ACP/indexer surface: wrong-chain → `-32042`, relay идёт
  через тот же mempool `insert`, explorer search — O(1) по индексам S3-P09.
- **#17** — extension: RPC/WS token bucket + `max_connections` → `-32045/-32046`;
  MCP -`-32029/-32030`; ACP sub-buckets.
- **#22** — release-pipeline v4.0.0-stage4 приходит с S4-VER-P02; на момент
  S4-VER-P01 подтверждение остаётся на верифицированных runs Stage 1.5/2
  (v3 run — red на `Sign artifacts`, зафиксировано BF-S3-P05).

**Остальные baseline** — regression green. **#20** — по-прежнему degenerate
(fee=0); fee market / AA — Stage 5. **#16/#17** net-часть — Stage 4 не меняет
Noise/gossip/Erlay (только поверхностные listener'ы и лимитеры).

**Итог Stage 4**: 30/30 enforced (4 новых: #27–#30; extensions #1/#7/#9/#10/#11/#12/#13/#17; 1 still deferred до Stage 5: #20 degenerate).

## Invariant Audit Table

| # | Invariant (ARCHITECT3 §5) | Stage 0 location | Stage 1 location | Stage 1.5 location | Stage 2 location | Stage 3 location | Stage 4 location | Test(s) | Status |
|---|---------------------------|------------------|------------------|--------------------|------------------|------------------|------------------|---------|--------|
| 1 | Вся валидность — из цепочки; `balances` — кэш | `validate_chain` в `src/main.rs` | `src/blockchain/state_cache.rs::validate_chain` + `rebuild_from_chain` | без изменений (+ contract_storage/receipts как derived) | без изменений (blockchain-слой Stage 2 не тронут) | persistence — RocksDB (`strangecoin-storage`), `rebuild_from_chain` авторитет; per-block adopt + crash-suite | **extension:** indexer/GraphQL, explorer и agent activity — derived из EventBus/chain; idempotent bootstrap/reindex, `INDEXER_FORMAT_VERSION=2` guard | `tests/state_cache.rs`, `tests/reorg.rs`, `tests/per_block_writes.rs`, `crates/strangecoin-storage/tests/crash_recovery.rs` (5); Stage 4: `tests/indexer.rs::event_bus_indexing_is_idempotent_and_graphql_is_deterministic`, `crates/strangecoin-indexer/src/service.rs::{bootstrap,reindex}` | ✅ Stage 4 ext |
| 2 | Каждая транзакция подписана, `sender == pubkey` (secp256k1) | `verify_transaction` в `src/main.rs` | core `consensus::verify_transaction` (`consensus.rs:343`) | без изменений | без изменений | без изменений (core не тронут) | без изменений (RPC принимает только канонические подписанные байты; SDK/wallet подписывают вне узла) | core `tests/consensus_proptest.rs`; `tests/block_executor.rs::rejects_unsigned_transfer`; `tests/two_clients.rs`; Stage 4: `tests/rpc_send_raw.rs::valid_signed_bytes_are_relayed_to_the_mempool` | ✅ regression |
| 3 | `hash <= target` для каждого блока при его difficulty | `validate_difficulty` (U256) | core `consensus::validate_difficulty` + `block_executor.rs::validate_target` | без изменений | без изменений | без изменений | без изменений (devnet instant-mine — regtest-only, тот же PoW-код) | `tests/pow.rs`, `tests/block_executor.rs::rejects_proof_of_work_above_target`, `tests/sync_headers.rs`, core `tests/u256.rs`; Stage 4: `tests/devnet_e2e.rs` (regtest scope) | ✅ regression |
| 4 | `apply_block`/`unapply_block` — обратные чистые функции | Implicit in `validate_chain` | core `state/inner.rs::apply_block:54` / `unapply_block:136` | extension: contract_storage + value_transfers_undo + constructor undo | без изменений | без изменений (state-персистентность — detail под #1) | без изменений (Stage 4 не трогает core state) | core `tests/state_roundtrip.rs` (4 proptest); core `tests/contract_storage_smt.rs`; vm-wasm `tests/contract_storage.rs`; e2e `tests/vm_transfer_to_contract.rs`, `tests/vm_deploy_call.rs` | ✅ regression |
| 5 | Хэш/подпись — на канонических байтах (`serialize`), не JSON | canonical binary, blake3; 19 golden vectors | core `serialize.rs` (FORMAT_VERSION) | extension: Receipt/Create/Call per-variant; header v7 | без изменений | witness v1 codec + snapshot `SCSNAP01` — свои детерминированные форматы | **extension:** ACP-envelope подпись = `blake3(canonical_json({message,sender_agent_id}))` (JSON здесь — канонический wire формат ADR-0030); MCP signing — canonical JSON `Value`→`BTreeMap`; consensus serialization не тронута | core `tests/serialize_golden.rs` (19/19); core `tests/witness.rs`; `crates/strangecoin-core/src/escrow.rs::selectors_are_stable_golden_bytes`; `crates/strangecoin-mcp/src/signing.rs` unit; `tests/mcp_server.rs::mcp_response_signature` | ✅ Stage 4 ext |
| 6 | Блок не содержит непроверимых транзакций/наград сверх эмиссии | `validate_chain`: coinbase ≤ reward | core `state/inner.rs` + grant-gate | без изменений | без изменений | без изменений | без изменений (faucet/devnet funding — реальные подписанные трансферы, не grant-блоки mainnet) | `tests/emission.rs`, `tests/grant_flag.rs`, `tests/block_executor.rs`, `tests/chain_id.rs`; Stage 4: `tests/faucet.rs::faucet_funds_devnet_and_enforces_daily_limit` | ✅ regression |
| 7 | Размеры сообщений/блоков всегда ограничены до аллокации | `MAX_MESSAGE_SIZE`/`MAX_BLOCK_SIZE`/`MAX_TX_SIZE` | те же лимиты | без изменений wire-лимитов | `crates/strangecoin-net/src/protocol.rs::MAX_MESSAGE_SIZE:25`; block/tx caps | snapshot header caps; file-based decode | **extension:** `MAX_RAW_TX_BYTES` (RPC), `max_batch_size=64`, `MAX_ACP_RELAY_BYTES`, MCP resource/page caps (`-32030`), WS connection caps, `MAX_MESSAGE_SIZE` net | net framing tests; `tests/block_executor.rs`; `tests/rpc_send_raw.rs::malformed_and_oversized_payloads_are_typed_errors`; `tests/rpc_eth_read.rs::batch_requests_preserve_order_and_are_bounded`; `tests/mcp_server.rs::mcp_resource_size_caps`; `tests/agent_acp_relay.rs::relay_rejects_replay_tamper_oversize_and_missing_session` | ✅ Stage 4 ext |
| 8 | Генезис детерминирован и совпадает у всех узлов | Per-network genesis ↔ expected hash | core `consensus.rs::EXPECTED_*_GENESIS_HASH` | extension: receipts_root=[0;32] | без изменений | без изменений | без изменений (snapshot fork в devnet сверяет commitment; network_id=3 только) | `tests/genesis_key.rs` (9), `tests/block_executor.rs::genesis_is_applied_to_an_empty_chain`; Stage 4: `tests/devnet_e2e.rs::devnet_fork_from_snapshot_restores_state_root` | ✅ regression |
| 9 | Секреты не пишутся на диск и не логируются | keystore AES-256-GCM + PBKDF2 | `src/wallet.rs`, `src/config.rs` — нет секретов | без изменений; VM без I/O | Ed25519 node keypair в `keystore/node/` | snapshot payload = state/tip (не keys) | **extension:** wallet вынесен в `crates/strangecoin-wallet/` (S4-res-P04); `agent_signer` default `none`, opt-in `node_seed`; HD-ключи только в keystore, config non-secret; faucet — отдельный HD hot-wallet | `tests/genesis_key.rs::consensus_source_has_no_genesis_seed`; `tests/agent_rpc.rs::keyless_node_fails_closed_and_stubs_stay_typed`; `src/config.rs::rpc_config_defaults_and_table_parse`; `tests/cli_wallet.rs` | ✅ Stage 4 ext |
| 10 | **Replay protection:** каждая tx содержит `chain_id`; сети несовместимы | `chain_id` в verify + mempool + block validation | core verify + mempool + block_executor; HELLO `network_id` | без изменений | HELLO-валидация + Noise nonce anti-replay | snapshot verify сверяет `network_id` | **extension:** RPC wrong-chain → typed `-32042`; ACP envelope привязан к сети; devnet fork smoothness только network_id=3 | `tests/network_id.rs::foreign_network_id_is_rejected_and_banned`; `tests/chain_id.rs` (5); `tests/snapshot_sync.rs::wrong_network_id_is_rejected`; Stage 4: `tests/rpc_send_raw.rs::real_facade_validates_nonce_chain_id_and_replay`, `tests/devnet_e2e.rs::dev_mnemonic_keys_are_isolated_to_regtest` | ✅ Stage 4 ext |
| 11 | **Nonce:** `account.nonce` строго инкрементируется | `validate_chain` nonce check; mempool | core `validate_nonce`; `state/inner.rs`; `mempool/mod.rs` | extension: constructor nonce++ | без изменений | nonce персистится в per-block state | **extension:** RPC raw-tx проходит тот же `mempool::insert`; relay не обходит проверку nonce; SDK подписывает с учётом `eth_getTransactionCount` | proptest `nonce_reject` (core); `tests/double_spend.rs`; `tests/two_clients.rs`; `tests/vm_deploy_call.rs`; Stage 4: `tests/rpc_send_raw.rs::real_facade_validates_nonce_chain_id_and_replay`, `tests/sdk_e2e.rs` | ✅ Stage 4 ext |
| 12 | **Transaction hash = commitment:** `txid` из канонических байт всей tx | `txid` from signed bytes | core `serialize.rs::txid:26` | extension: receipts key = txid | без изменений | индекс `txid→(height,index)` (S3-P09) | **extension:** explorer `/api/v1/txs/{txid}` и search — O(1) point-get по индексу S3-P09, без скана; GraphQL indexer использует те же txid | core golden-vector tests; `tests/indices.rs::indices_written_on_adopt_and_lookups_are_o1`; Stage 4: `crates/strangecoin-api/tests/explorer_rest.rs::search_golden_vectors_and_point_lookups`, `tests/indexer.rs` | ✅ Stage 4 ext |
| 13 | **Mempool basic rules:** подпись, dup, nonce, chain_id, balance | `mempool/insert()` | `src/mempool/mod.rs::insert:80` | без изменений | gossip-announced txs идут тот же insert | mempool CF, delete-on-mine | **extension:** `eth_sendRawTransaction`, agent relay и SDK deploy идут через тот же insert; RBF не ослаблен | `tests/rbf.rs` (5), `tests/two_clients.rs`, `tests/net_gossip.rs`; Stage 4: `tests/rpc_send_raw.rs`, `tests/agent_acp_relay.rs`, `tests/sdk_e2e.rs` | ✅ Stage 4 ext |
| 14 | **Graceful shutdown:** `Drop` для storage/wallet/network | `Drop` for Node/Wallet/Storage | `Drop` for `Node` (`src/lib.rs:526`) | без изменений; tokio graceful | network workers — `tokio::spawn`; `Drop for Node` | `Drop for RocksDbEngine` → flush CF; stale-LOCK auto-release | без ослабления: opt-in listener'ы RPC/MCP/ACP/indexer/explorer/faucet живут в том же процессе и останавливаются вместе с узлом; smoke-тесты закрывают listener'ы явно | `tests/concurrency.rs::deadlock_test_blockchain_wallet_lock_order`; `tests/two_clients.rs::node_runs_on_tokio_and_shuts_down_cleanly`; `crates/strangecoin-storage/tests/crash_recovery.rs::stale_lock_is_auto_released_after_child_kill`; Stage 4: `tests/{rpc_eth_read,mcp_server,indexer}_*.rs` teardown | ✅ regression |
| 15 | **Block gas limit:** `gas_used <= block_gas_limit` | deferred Stage 1.5 | deferred Stage 1.5 | core `vm/gas.rs::BLOCK_GAS_LIMIT` = 1M; `block_executor.rs` | без изменений | без изменений | без изменений (verify-path witness v2 переиспользует тот же лимит — S4-res-P03) | `tests/vm_gas_exhaustion.rs` (3); `tests/vm_deploy_call.rs`; vm-wasm `tests/gas_metering.rs`; Stage 4: `crates/strangecoin-core/tests/witness.rs::witness_v2_verify_path_is_gas_bounded` | ✅ regression |
| 16 | **P2P framing:** length-prefixed, проверка размера ДО аллокации | `network/protocol.rs` | `src/network/protocol.rs::read_length_prefixed` | без изменений | Noise encrypted framing, `MAX_MESSAGE_SIZE` до аллокации | без изменений | без изменений (WS/HTTP listener'ы — отдельный JSON-RPC слой со своими лимитами; Noise transport не тронут) | net framing unit; `tests/net_noise_handshake.rs`; fuzz `noise_handshake.rs` | ✅ regression |
| 17 | **Rate limiting:** лимит сообщений/сек и per-message; нарушение → бан | `RateLimiter` sliding window | `rate_limiter.rs::check/check_class/ban` | без изменений | token bucket per peer + per-message caps + ban threshold | без изменений | **extension:** RPC per-IP bucket `-32045`, `max_connections` `-32046`; MCP `-32029/-32030`; ACP sub-buckets `MessageType::Acp*`; explorer rate limit; faucet per-IP/address UTC-day | `tests/rate_limit.rs`; `tests/net_rate_limit_integration.rs`; Stage 4: `tests/rpc_rate_limit.rs` (3), `tests/mcp_server.rs::mcp_write_tool_auth_fail_closed`, `tests/faucet.rs::faucet_funds_devnet_and_enforces_daily_limit`, `crates/strangecoin-api/tests/explorer_rest.rs::injected_clock_rate_limit` | ✅ Stage 4 ext |
| 18 | **Event log:** каждый tx имеет `Receipt`; receipts неизменны | deferred Stage 1.5 | deferred Stage 1.5 | core `vm/result.rs::Receipt` + `receipts_root` | без изменений | receipts — derived, не персистятся | без изменений (RPC `eth_getTransactionReceipt` честно tip-only, MCP/explorer не фабрикуют логи) | core `tests/receipts.rs` (13); vm-wasm `tests/events_and_receipts.rs` (10); e2e `tests/receipts.rs` (4); TLA+ `ReceiptsRootMatch`; Stage 4: `tests/rpc_eth_read.rs::receipt_is_tip_only_and_logs_are_filtered`, `::eth_call_and_historical_requests_are_honest` | ✅ regression |
| 19 | **State root match:** `state.root_after(block) == block.state_root` | deferred Stage 1 | core `state/mod.rs::root_after` | extension: contract storage + receipts_root | без изменений | snapshot verify recompute | без изменений (indexer/explorer — derived projections, не меняют root; witness v2 пере-коммитит root) | core `tests/contract_storage_smt.rs` (9); core `tests/state_root.rs`; `tests/state_root.rs`; Stage 4: `tests/stateless_vm_differential.rs`, `tests/indexer.rs`, `tests/devnet_e2e.rs::devnet_fork_from_snapshot_restores_state_root` | ✅ regression |
| 20 | **Fee invariant:** `fee_burned + fee_to_miner = total_fees`; gas limit | deferred Stage 5 | `core::economics::fee_market` (S5-core-P03 / ADR-0039) | degenerate: fee=0 до активации SCIP-3 | без изменений | без изменений | **S5-core-P03:** `decompose_fee` делает распад точным по построению; `validate_block_fees` отвергает поддельный `base_fee_per_gas` и битые fee-поля; burn — списание без кредита (total supply падает), tip — отдельный кредит coinbase-получателю; transfers резервируют 21_000 gas; `FEE_SC_PER_GAS` удалён | `crates/strangecoin-core/src/economics/fee_market.rs` units; `tests/eip1559.rs` (tamper→reject, burn accounting, RBF-by-tip, property 1000 блоков); gas-половина — `tests/vm_gas_exhaustion.rs` | ✅ enforced post-SCIP-3 (кандидат #31 — S5-VER-P01) |
| 21 | **Consensus versioning:** `consensus_version <= current`; активация по высоте | deferred Stage 1 | core `governance/scip.rs`; `consensus_manager.rs` | без изменений | без изменений | SCIP-gated фичи НЕ реализованы | без изменений (witness v2 / snapshot wire — implementation detail, не consensus rule; capability bit, не version bump) | `tests/consensus_version.rs` (3); core scip tests (5); `tests/block_executor.rs::rejects_stale_consensus_version` | ✅ regression |
| 22 | **Reproducible builds:** CI публикует SLSA provenance + cosign | `.github/workflows/release.yml` | release.yml (LTO, remap, cosign, SLSA L3) | без изменений; vm-wasm в release | CI fuzz matrix + network targets (S2-P21); release v2.0.0-stage2 | v3.0.0-stage3 run (#14) — failure на `Sign artifacts` (BF-S3-P05); v4.0.0-stage4 release — S4-VER-P02 | без изменений (code); v4 release-pipeline проверяется S4-VER-P02, до тех пор подтверждение — на v2.0.0-stage2 | run 38071514479 (v0.0.1-rc1, 13/13); run 40897214764 (v2.0.0-stage2, 13/13, 26 assets); run 44571036571 (v3.0.0-stage3, **failure** — `docs/stage3/STAGE3_SUMMARY.md` §7.1); `docs/security/REPRODUCIBLE_BUILDS.md` | ✅ regression (v4 — S4-VER-P02) |
| 23 | **Schema version guard:** другой `SCHEMA_VERSION` → fail-closed | — | — | — | — | `SCHEMA_VERSION=2`, v1 — one-shot rewrite, другая → `SchemaVersion` | **extension:** `INDEXER_FORMAT_VERSION=2` fail-closed с regenerate-hint; v1 индексных БД не мигрируется; `rusty-leveldb` удалён — `.leveldb` → fail-closed | `crates/strangecoin-storage/tests/rocks_engine.rs::schema_version_guard_fails_closed_on_mismatch_and_corruption`; `tests/account_codec_migration.rs`; Stage 4: `crates/strangecoin-indexer/src/graphql.rs::format_version_one_is_rejected_with_regenerate_hint`, `tests/legacy_leveldb_guard.rs` | ✅ regression (S4 ext) |
| 24 | **Crash atomicity:** kill во время write → reopen консистентен | — | — | — | — | WriteBatch + WAL; kill-sweep k∈{0,1,5,50}; stale-LOCK | без изменений (Stage 4 не меняет storage engine; ACP lifecycle/meta пишутся тем же атомарным batch) | `crates/strangecoin-storage/tests/crash_recovery.rs` (5); `tests/rocks_engine.rs`; Stage 4: `src/storage/acp_lifecycle.rs::put_get_by_txid_and_restart_roundtrip` | ✅ regression |
| 25 | **Snapshot commitment:** подделка checksum/network_id/root/tip → import невозможен | — | — | — | — | `verify_file` 4-step + `NotFreshDatabase` | **extension:** wire `GET_SNAPSHOT` — commitment-first, `verify_bytes`/`import_bytes`, 4-step verify до тела; chunk caps + `SnapshotViolation` | `tests/snapshot_sync.rs` (6); `tests/snapshot_wire.rs::{forged_chunk_is_rejected_by_storage_commitment_verify,wrong_network_id_is_rejected_before_body_download,stale_snapshot_is_rejected}` | ✅ regression (S4 wire ext) |
| 26 | **Pruning boundary:** current state/blocks/meta не прюнятся | — | — | — | — | `sweep` только `state_history` старше window; archival no-op | без изменений (pruning не тронут Stage 4; indexer имеет собственный retention, не трогает node state) | `tests/pruning.rs` (6); unit `pruning.rs` (7); `crates/strangecoin-indexer/src/store.rs` bounded projections | ✅ regression |
| 27 | **RPC write fail-closed:** узел не подписывает транзакции; write/stub — typed errors | — | — | — | — | — | **new (S4-core-P01/AI-P06):** `eth_sendTransaction` → `-32040` (node has no wallet keys); `agent_signer="none"` default; `-32601` для Stage 5 stubs; explorer REST 405 на write; loopback-only bind | `tests/rpc_send_raw.rs` (4: `node_signing_is_honestly_unsupported`, `malformed_and_oversized_payloads_are_typed_errors`, `valid_signed_bytes_are_relayed_to_the_mempool`, `real_facade_validates_nonce_chain_id_and_replay`); `tests/agent_rpc.rs::keyless_node_fails_closed_and_stubs_stay_typed`, `::agent_methods_contain_no_hardcoded_fixtures`; `crates/strangecoin-api/tests/explorer_rest.rs::write_methods_are_refused_and_cache_headers_are_honest`; `src/config.rs::rpc_config_defaults_and_table_parse` | ✅ new (S4-VER-P01) |
| 28 | **MCP determinism:** все outputs — pure function chain state; byte-identical + подпись | — | — | — | — | — | **new (AI-P02/AI-P07):** N=3 servers byte-identical dispatch; canonical JSON `BTreeMap` + Ed25519 envelope; cursor-пагинация, bounded history ≤64, token bucket `-32029`/`-32030`, fail-closed сессия на write-tools на stdio и HTTP | `tests/mcp_server.rs` (15: `mcp_determinism_3_nodes`, `mcp_response_signature`, `mcp_write_tool_real_session_authorization`, `mcp_pagination_determinism`, `mcp_resource_size_caps`, `mcp_eventsubscription_frame_bounded`, ...); `crates/strangecoin-mcp/tests/determinism.rs` (2, feature `determinism-fuzz`); `fuzz/fuzz_targets/mcp_determinism.rs` (11 arms, CI-only) | ✅ new (S4-VER-P01) |
| 29 | **ACP replay/escrow linkage:** #25 nonce + #24 escrow на direct + relay путях | — | — | — | — | — | **new (AI-P03/AI-P08/AI-P09):** `admit_nonce` write-ahead до escrow/signature; `verify_escrow` #24; `RealEscrowVault` receipt-checked; `acp/lifecycle/` + `bytx/` в meta CF одним batch; height-only `sweep_timeouts_at`; relay (:9002) и JSON-RPC (:8545) используют тот же handler — идентичный settlement | `tests/acp_messages.rs` (8: `acp_replay_rejected`, `acp_escrow_fraud_rejected`, `acp_negotiate_task_settle_e2e`, `acp_revoke_after_timeout`, ...); `tests/acp_settlement.rs` (3: `settlement_moves_real_funds_and_state_is_persisted`, `timeout_is_height_based_and_auto_refunds_once`); `tests/agent_acp_relay.rs` (2: `direct_and_relay_paths_yield_identical_on_chain_settlement`, `relay_rejects_replay_tamper_oversize_and_missing_session`); `tests/agents_three_party.rs::three_agent_acp_chain_settle`; unit `acp_lifecycle.rs` (2) | ✅ new (S4-VER-P01) |
| 30 | **Indexer reorg-consistency:** reorg → Phase A delete → Phase B put; курсор детерминирован | — | — | — | — | — | **new (S4-core-P07/AI-P06):** EventBus-driven ingest, idempotent reindex (`delete_height_ops` до записи), reorg до common ancestor + один atomic batch, GraphQL/REST height-ordered, `INDEXER_FORMAT_VERSION=2` fail-closed | `tests/indexer.rs` (3: `event_bus_indexing_is_idempotent_and_graphql_is_deterministic`, `reorg_rolls_back_superseded_tail_then_reindexes`, `two_agent_acp_activity_and_batch_are_real_index_rows`); `crates/strangecoin-indexer/src/{service.rs,store.rs,schema.rs,graphql.rs}` unit ( determinism/cursor/format guard); `tests/agent_rpc.rs::e2e_session_batch_block_indexer_activity` | ✅ new (S4-VER-P01) |

### Registering notes (S4-VER-P01)

- **#27** — fail-closed по умолчанию: `agent_signer="none"` в `RpcConfig` +
  отсутствие node-side key storage (anti-goal S4-core-P01); `node_seed` —
  осознанный opt-in, не меняющий default. Explorer write → 405; stub'ы AA/
  sponsor — `-32601` со ссылкой на Stage 5, не «тихий success».
- **#28** — детерминизм не требует wall clock: `BlockHeader.timestamp` —
  consensus-поле; `Instant::now()` только в rate-limit/metrics edge; N=3
  byte-identity + подпись фиксируются и в fuzz-таргете (11 arms).
- **#29** — nonce write-ahead на всех трёх путях (direct/agent relay/JSON-RPC
  relay) — один `AcpHandler`; direct-vs-relay differential в
  `tests/agent_acp_relay.rs`. FBP: ACP-lifecycle проекции в indexer keyed by
  task и не ревертируются на reorg (ADR-0024 Amendment C) — это derived UI,
  не consensus state; зафиксировано в `RESIDUAL_RISKS_STAGE5_PLUS.md` §2.
- **#30** — indexer — derived слой; reorg-consistency означает согласованность
  с node-цепочкой после `NodeEvent::BlockReorged`, а не participation в
  консенсусе; v1 indexer-БД не мигрируется (regenerate, format guard).
- **#22** — v4.0.0-stage4 tag/release — S4-VER-P02; на момент этого аудита
  инвариант подтверждён на v2.0.0-stage2 (v3 run red — BF-S3-P05).
- Нумерация: #27–#30 — Stage 4 additions из `analytics/prompt-stage4.md`
  S4-VER-P01 (в ARCHITECT3 §5 baseline-таблицу не входят).

## Regression Audit Results (S4-VER-P01, 2026-12-08)

- **Compilation / Type Safety**: ✅ `cargo clippy --all-targets -- -D warnings` — exit 0, 0 warnings, `Finished dev profile in 1m 50s` (`CLIPPY_EXIT=0`, `target/s4ver_clippy.log`).
- **Workspace suite**: ✅ `cargo test --workspace -j 2` — detached, Windows host preamble; `-j 2` — лечение parallel-link gotcha. **160 suites / 1453 passed / 0 failed**, `EXITCODE=0` (`target/s4ver_workspace.log`, 2026-12-08 23:22). Baseline Stage 3 — **101 suite / 912 passed / 0 failed** (`docs/stage3/STAGE3_SUMMARY.md` §3); дельта Stage 4: **+59 suites / +541 passed** (RPC/MCP/ACP/indexer/faucet/agent/web/SDK/devnet/metrics/wallet-crate/wire). Feature-gated suites (`tests/indexer.rs` — `indexer`, explorer e2e — `explorer`, MCP `determinism.rs` — `determinism-fuzz`) в дефолтном прогоне не запускаются; их зелёные счётчики зафиксированы в `analytics/BACKLOG.md` по каждому промпту (S4-core-P05/P07, AI-P02) — FBP, не «не проверено».
- **Fuzz**: локальный fallback green — `canonical_decode_soak`: **397,553 inputs / 0 panics за 10 s** (`SOAK_EXIT=0`, `target/s4ver_fuzz_smoke.log`); coverage-guided 15 nightly target'ов (`.github/workflows/nightly.yml`, job `fuzz`, `continue-on-error: true`) ⚠️ **не верифицировано локально + причина** — cargo-fuzz требует libFuzzer C++/ASan, недоступных на `x86_64-pc-windows-gnu` (`fuzz/README.md`); CI-run с хоста неверифицируем (нет `gh` CLI). Прецедент FBP08/FBP11.
- **Web (vitest/axe)**: ✅ локально **green** на portable Node 22.23.5 / npm 10.9.9 (`--pool=threads --maxWorkers=1`, чтобы обойти timeout forks-воркеров при параллельной линковке cargo) — explorer **21/21** + axe **6/6 (0 critical)** + i18n 2/2; agent console **27/27** + axe **5/5 (0 critical)** + i18n 2/2; faucet **16/16** + axe **2/2 (0 critical)** + i18n 2/2 (`target/s4ver_{explorer_web,agent_console,faucet_web}_retry*.log`). Первый параллельный прогон с дефолтным `forks`-пулом дал 3 unhandled `Timeout waiting for worker to respond` на каждом SPA при загруженном CPU — FBP, перезапуск с threads/1 worker убрал проблему; CI jobs `web-ui`/`agent-console-web`/`faucet-web` остаются авторитетными (`npm ci`, `npm audit --audit-level=high`, axe). Pages deploy — CI-only.
- **No regressions**: ✅ 30/30 enforced; Stage 4 extensions #1/#7/#9/#10/#11/#12/#13/#17, новые #27–#30 покрыты тестами S4-core P01/P05/P07, AI-P02/P03/P06/P07/P08/P09; regression Stage 0–3 сохранена.

## Residual / Deferred

| # | Residual | Fix path |
|---|----------|----------|
| 20 | Fee market stub: fee=0; AA/paymaster — typed `-32601` | Stage 5 (EIP-1559, AA, sponsor) |
| — | ACP-lifecycle проекции indexer не ревертируются на reorg (derived UI) | ADR-0024 Amendment C; `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` §2 |
| — | v1 indexer-БД не мигрируется (regenerate) | `INDEXER_FORMAT_VERSION=2` fail-closed |
| — | Web axe: color-contrast отключён в jsdom (нет layout) | `gen_tokens.py --check` + ручная проверка fokus/keyboard (PR checklist) |
| — | MCP CLI interop (`STRANGECOIN_MCP_CLI_TEST=1`) | env-gated, CI-only |
| — | Ledger / Docker compose / systemd / release assets | CI-only или ops-runtime (нет daemon'а/железа/gh на хосте) |
| — | Verkle/state expiry/receipts prune, Block-STM, TLA+ network | SCIP / Stage 6 carry-over (precedent Stage 3) |
| — | 2 ops-gate (BUG-S1-013/015) + SCIP-0001 | mainnet freeze (human ops) |

## Historical Context

- **Stage 0**: `docs/stage0/INVARIANTS_ENFORCED.md` (17/5/0)
- **Stage 1**: `docs/stage1/INVARIANTS_ENFORCED.md` (19/0/2/1)
- **Stage 1.5**: `docs/stage1.5/INVARIANTS_ENFORCED.md` (22/0/0 после S1.5-FBP08)
- **Stage 2**: `docs/stage2/INVARIANTS_ENFORCED.md` (22/0/0 после S2-P23: #16/#17 extensions)
- **Stage 3**: `docs/stage3/INVARIANTS_ENFORCED.md` (26/0/0 после S3-P14: #23–#26 новые)
- **Stage 4**: this document (30/0/0 после S4-VER-P01: #27–#30 новые; #1/#7/#9/#10/#11/#12/#13/#17 extensions; #20 degenerate)
- **Migration**: strangler — core (`strangecoin-core`), network (`strangecoin-net`), storage (`strangecoin-storage`), wallet (`strangecoin-wallet`), indexer (`strangecoin-indexer`), SDK (`strangecoin-sdk`), MCP (`strangecoin-mcp`), UI (`strangecoin-ui`); монолит — orchestrator

---

**Related**: `docs/stage3/INVARIANTS_ENFORCED.md` · `docs/stage4/THREAT_MODEL_STAGE4.md` · `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` · `docs/security/THREAT_MODEL.md` v4.0 · `analytics/prompt-stage4.md` S4-VER-P01 · ADR-0028..0036
