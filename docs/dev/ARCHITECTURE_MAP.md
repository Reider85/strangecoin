# Architecture Map (detailed)

> Detailed crate/file map and storage/config notes moved out of `AGENTS.md`. `AGENTS.md` keeps a compact summary.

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

## Lock Ordering (critical — see `src/error.rs`)

1. **blockchain** (via `BlockchainFacade`, internally `RwLock`) — outer, first
2. **peer_manager** (`RwLock` в `crates/strangecoin-net/src/peer/manager.rs` после S2-P12) — middle, second
3. **connection_pool** (`Mutex` в `crates/strangecoin-net/src/peer/pool.rs` после S2-P12) — inner-network, third
4. **wallet** (file-based keystore lock) — inner, last

**Никогда** не брать wallet lock holding blockchain write lock из другого call site. **Никогда** не брать `connection_pool.Mutex` holding `peer_manager.RwLock` write из network worker thread, который одновременно может дернуть `BlockchainFacade` для валидации блока — это создаёт deadlock. Если network worker должен валидировать блок — отпустить `peer_manager` lock до вызова `BlockchainFacade`.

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
