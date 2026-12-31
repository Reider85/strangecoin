# THREAT_MODEL.md — Strangecoin Threat Model (STRIDE)

**Версия:** 5.0 (S5-VER-P01)
**Дата:** 2026-12-24
**Статус:** Stage 5 complete (V-61..V-66: threshold key holder, bundler censorship, base-fee manipulation, paymaster quota abuse, poisoned ACP relay, SCIP signaling spam; 35/35 инвариантов, `docs/stage5/INVARIANTS_ENFORCED.md`); Stage 4 complete — wire snapshot-векторы `V-48..V-50` добавлены в S4-res-P01; witness-v2 `V-51/V-52` — в S4-res-P03; dev-experience surface `V-53..V-60` — в S4-VER-P01 (MCP — AI-P07; Stage 3 — S3-P14; Stage 2 — S2-P23; Stage 1.5 — S1.5-P18; Stage 1 — S1-P21; Stage 0 — D02)
**Источник:** `analytics/ARCHITECT3.md` §6 (25 векторов атак) + `analytics/retro-stage0.md` (§4.3, §4.4, §8.2) + `analytics/prompt-stage1.md` S1-P21 (векторы Stage 1) + `analytics/prompt-stage1.5.md` S1.5-P18 (V-18..V-21 митигации Stage 1.5) + `analytics/prompt-stage2.md` S2-P23 (V-1/V-2/V-14/V-15/V-16/V-17/V-24 митигации Stage 2) + `analytics/prompt-stage3.md` S3-P14 (V-43..V-47 — storage/snapshot/witness/pruning векторы Stage 3) + `analytics/prompt-stage4.md` AI-P07 (V-MCP-01/02 — MCP poisoning и rate limit; namespace см. §5c) + `analytics/prompt-stage4.md` S4-res-P01 (V-48..V-50 — wire snapshot eclipse/flood/freshness) + `analytics/prompt-stage4.md` S4-res-P03 (V-51/V-52 — witness-v2 proof forgery / verify-path gas exhaustion) + `analytics/prompt-stage4.md` S4-VER-P01 (V-53..V-60 — JSON-RPC/WS, MCP session abuse, ACP relay, faucet, indexer, web XSS/CORS, npm supply-chain) + `analytics/prompt-stage5.md` S5-core-P04 (V-61 — threshold encryption key-holder abuse / premature decryption, ADR-0040) + `analytics/prompt-stage5.md` S5-VER-P01 (V-62..V-66 — bundler censorship, base-fee manipulation, paymaster quota abuse, poisoned ACP relay, SCIP signaling spam; 35/35 инвариантов; amendment-first аудит)
**Связанные документы:** `INCIDENT_RESPONSE.md`, `ARCHITECT3.md`, `ROADMAP3.md`, `docs/stage1/INVARIANTS_ENFORCED.md`, `docs/stage1.5/INVARIANTS_ENFORCED.md`, `docs/stage1.5/THREAT_MODEL_STAGE1_5.md`, `docs/stage2/INVARIANTS_ENFORCED.md`, `docs/stage2/THREAT_MODEL_STAGE2.md`, `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md`, `docs/stage3/INVARIANTS_ENFORCED.md`, `docs/stage3/THREAT_MODEL_STAGE3.md`, `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`, `docs/stage4/INVARIANTS_ENFORCED.md`, `docs/stage4/THREAT_MODEL_STAGE4.md`, `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md`, `docs/stage5/INVARIANTS_ENFORCED.md`, `docs/stage5/THREAT_MODEL_STAGE5.md`, `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`, `fuzz/README.md`

---

## 1. Введение

### 1.1 Scope

Настоящий документ описывает threat model для Strangecoin (Stage 0 — v1.0.0, Stage 1 — v1.1.0-stage1, Stage 1.5 — WASM smart contracts).
Анализ охватывает следующие подсистемы:

**Stage 0:**
- **Консенсус:** PoW валидация, difficulty retargeting, genesis, emission
- **Криптография:** secp256k1 подписи, blake3 хеши, каноническая сериализация
- **Сеть (P2P):** TCP соединения, gossip, sync, rate limiting
- **Хранение:** LevelDB, keystore (AES-256-GCM + PBKDF2)
- **Mempool:** валидация, eviction, лимиты
- **Кошелёк:** keystore шифрование, sign/verify
- **Сборка:** CI/CD, reproducible builds, signatures

**Stage 1 (добавлено в S1-P21):**
- **strangecoin-core:** serialize, consensus, state, economics, governance — 0 I/O
- **Заголовок блока:** `state_root` (Verkle Trie), `tx_root` (merkle), `consensus_version`
- **StateWitness:** генерация/проверка stateless-валидации (API ядра)
- **Headers-first sync:** GET_HEADERS/HEADERS/GET_BLOCKS/BLOCKS, выбор вершины по cumulative work
- **SyncEngine:** inbox pattern, разрыв цикла network↔blockchain
- **Mempool RBF:** feerate, find_replaceable, лимиты замен
- **network_id:** genesis + HELLO, изоляция сетей (mainnet=1, testnet=2, regtest=3)
- **bech32-адреса:** HRP sc1/tsc1/rsc1 с контрольной суммой
- **EventBus:** crossbeam multi-subscriber (BlockApplied, TxRejected, …)
- **governance:** SCIP skeleton + activation height (инвариант №21)
- **tokio:** async-рантайм для новых подсистем

**Stage 1.5 (добавлено в S1.5-P18):**
- **strangecoin-vm-wasm:** WasmiExecutor (wasmi 2.0), instruction-level gas metering (ADR-0014)
- **Tx types:** transfer / create / call (S1.5-P08); account model EOA + Contract (S1.5-P07)
- **Host functions:** 13 whitelisted (crypto/storage/calls/context/logs, S1.5-P10)
- **Precompiles:** 7 адресов 0x01-0x07 (ecrecover/sha256/keccak/blake3/ed25519/bls NotImplemented/modexp, ADR-0015)
- **Reentrancy guard + limits:** `non_reentrant` ABI flag, MAX_CODE_SIZE/MAX_STORAGE_PER_CONTRACT/MAX_CALL_DEPTH/MAX_MEMORY_PAGES/MAX_STACK_HEIGHT (S1.5-P13)
- **Events/Receipts:** `Receipt { gas_used, logs, status }` на каждый tx, receipts sub-trie (S1.5-P14, инвариант #18)
- **Contract storage:** SMT sub-trie per contract, `storage_root` в account leaf, block gas limit (S1.5-P15, инвариант #19 extension / #15)
- **Fuzzing:** host_functions / gas_metering / storage_trie / differential wasmi-vs-wasmtime (S1.5-P16)

**Stage 2 (добавлено в S2-P23):**
- **strangecoin-net:** network runtime вынесен в отдельный крейт `crates/strangecoin-net/` (strangler, S2-P05/S2-P06)
- **Noise Protocol Framework:** XX handshake (snow crate), ChaCha20-Poly1305 transport, monotonic nonces anti-replay, forward secrecy (S2-P07/S2-P08; ADR-0020)
- **Ed25519 node identity:** internal P2P auth (`NodeId = blake3(pubkey)`, auth blob в handshake rounds 2/3; S2-P09) — segregated от secp256k1 wallet keys
- **HELLO capabilities:** `MIN_PROTO_VERSION=2`, network_id + capability bitfield (S2-P10)
- **Peer discovery:** hard-coded seed IPs + DNSSEC validation (hickory-resolver) + ADDR gossip, multi-source bootstrap (S2-P11; V-16)
- **Peer management:** peer_store / peer_manager / connection_pool split, per-IP-range Sybil cap, ban state machine + persistent bans в network.json (S2-P12/S2-P17; ADR-0022)
- **Gossip:** INV / GET_DATA / TX / BLOCK announce + broadcast, per-peer dedup (S2-P13)
- **Compact blocks:** BIP 152 siphash short IDs + fill-up из mempool (S2-P14)
- **Erlay:** mincut reconciliation + fallback full relay (S2-P15; ADR-0021)
- **Rate limiting:** token bucket per peer + per-message caps + ban threshold, wiring в connection loop (S2-P16; ADR-0023)
- **Peer scoring:** weighted 4-factor formula, warn → temp ban → persistent ban ladder (S2-P17)
- **Cleanup/async:** deprecated v0.8.6 messages удалены (S2-P18); network workers на `tokio::spawn` (S2-P19)
- **Shadow tooling:** replay + consensus divergence detector (S2-P20)
- **Fuzzing + интеграционные тесты:** 4 network fuzz targets (S2-P21); `tests/net_*.rs` (S2-P22)

**Stage 3 (добавлено в S3-P14):**
- **strangecoin-storage:** storage runtime вынесен в отдельный крейт `crates/strangecoin-storage/` (strangler, S3-P04; RocksDB backend `rocksdb = "=0.25.0"`, 7 CF, schema versioning `SCHEMA_VERSION=2` после BF-S3-P02; v1 — читаемая legacy-версия для one-shot rewrite, ADR-0024)
- **Crash recovery:** атомарный WriteBatch + WAL restore + kill-sweep suite + stale-LOCK auto-release (S3-P06/S3-P10; инварианты #23/#24)
- **Миграция:** one-shot LevelDB→RocksDB (parse-all fail-closed, temp + atomic rename, `.leveldb.bak`; S3-P08); per-block keys + mempool CF + `state_history` (S3-P07)
- **O(1)-индексы:** txid→(height,index), hash→height, contract→storage-root cache + LRU block/tx cache (S3-P09/S3-P10)
- **Stateless wire witnesses:** canonical `StateWitness` codec (`WITNESS_FORMAT_VERSION=1`) + node light path + facade verify (S3-P11; ADR over SMT, Verkle SCIP-gated)
- **State pruning:** height-window sweep `state_history` + archival mode + expiry markers (S3-P12; ADR-0025, boundary-инвариант #26)
- **Snapshot sync:** file-based export/import + commitment verification (blake3 checksum → network_id → state-root → tip; S3-P13; ADR-0026)

**Stage 4 (добавлено в S4-VER-P01):**
- **JSON-RPC/WS:** opt-in `[rpc]` listener (`eth_*`/`sc_*`, HTTP :8545 + WS :8546), typed errors, signing не в узле (`eth_sendTransaction` → `-32040`), token bucket + `max_connections`, devnet `sc_*` (S4-core-P01/P04)
- **HD wallet + SDK:** BIP-39/44 (en + вендоренный ru), keystore import/export, Ledger feature-gated; `cargo-strangecoin new|test|deploy|verify|fuzz`, Rust/TS/Python SDK (S4-core-P02/P03, AI-P05; ADR-0028)
- **Indexer/GraphQL + explorer:** derived data из EventBus, reorg Phase A/B, `INDEXER_FORMAT_VERSION=2`, REST `/api/v1/*` с O(1)-поиском по индексам S3-P09 (S4-core-P05/P07; ADR-0024 Amendment B)
- **Faucet:** testnet/regtest-only сервис с отдельным HD hot-wallet, UTC-день per-IP/per-address quota в RocksDB, captcha, JSONL для агентов (S4-core-P06)
- **MCP hardening:** 7 tools / 4 resources, stdio + HTTP+SSE, подписанные ответы, fail-closed `SessionAuthorizer`, cursor-пагинация и token bucket (AI-P02/P07; ADR-0029, V-MCP-01/02)
- **ACP:** 4 wire-сообщения, real `EscrowVault` с receipt-check, perсистентный lifecycle + height-only timeout, relay через `agent_*`/JSON-RPC (AI-P03/P08/P09; ADR-0030, V-ACP-01)
- **Web UI:** 3 SPA (explorer/agent console/faucet) + docs-site + единый design system (tokens/i18n), axe/vitest gates (S4-ui-P01..P04; ADR-0031/0036)
- **Metrics/ops:** opt-in Prometheus `/metrics` + OTel bridge, wallet crate, LevelDB window закрыт, Docker/systemd packaging (S4-core-P08, S4-res-P04)
- **Wire extension:** `GET_SNAPSHOT`/`SNAPSHOT_*`, `GET_WITNESS`/`WITNESS` v1/v2, capability `Snapshot`/`Witness`/`WitnessV2` (S4-res-P01..P03; V-48..V-52)

**Stage 5 (добавлено в S5-VER-P01):**
- **Governance / SCIP:** on-chain signaling (`BlockHeader.scip_signals`), ≥75% cumulative work, 2016-block окна, монотонный `ActivationRegistry`, SCIP-0003..0007 (S5-core-P01/P02/P03/P04/P05/P07; V-66, #35)
- **Экономика:** tail emission activation (SCIP-0004), EIP-1559 `base_fee_per_gas` + burn/tip (SCIP-0003, #20/#31), sealed/reveal encrypted mempool `TX_TAG_SEALED=3`/`TX_TAG_REVEAL=4` (SCIP-0005, V-61, #34), `ValidatorDeposit` staking skeleton (SCIP-0007, #19)
- **Account Abstraction:** UserOp codec v1 + isolated pool + EntryPoint precompile `0x08` + opt-in bundler (SCIP-0006, V-62, #32), live paymaster / `agent_sponsorTx` (ADR-0032, V-64, #33)
- **Agent-economy:** 11 MCP tools / 7 resources + opt-in 2025-03-26 streamable HTTP, fee/UserOp/escrow subscriptions (S5-mcp-P01/P02), third-peer ACP wire relay `0x1A` (ADR-0034, V-65), fee-aware ACP quotes + multi-node P2P agent devnet (S5-acp-P01/P02), fee/AA UX + mobile PWA strategy (S5-ui-P01..P03; ADR-0033/0031 Am.H)

### 1.2 Assumptions

1. **Сеть:** асинхронная, доставка сообщений не гарантирована, задержки переменны
2. **Узлы:** некоторые узлы могут быть враждебными (Byzantine fault tolerant)
3. **Каналы:** TCP соединения перехватываются (plaintext на Stage 0/1/1.5; **Noise Protocol XX + ChaCha20-Poly1305 с Stage 2** — S2-P07/S2-P08; residual: первое соединение к unpinned peer — TOFU, pinning через node_id)
4. **Время:** системные часы узлов могут быть смещены (±几小时)
5. **Хранилище:** локальный диск может быть скомпрометирован (physical access)
6. **Адаптер:** обладает вычислительными ресурсами <50% от общей мощности сети

### 1.3 Trust Boundaries

```
┌─────────────────────────────────────────────────────────┐
│                    Trust Boundary 1                      │
│              (Local Node — Full Trust)                   │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐              │
│  │ Wallet   │  │ Consensus│  │ Storage  │              │
│  │ (keys)   │  │ (rules)  │  │ (LevelDB)│              │
│  └────┬─────┘  └────┬─────┘  └────┬─────┘              │
│       │              │              │                    │
│       └──────────────┼──────────────┘                    │
│                      │                                  │
├──────────────────────┼──────────────────────────────────┤
│                      │ Trust Boundary 2                 │
│              (P2P Network — Distrust)                   │
│                      │                                  │
│  ┌──────────┐  ┌─────┴────┐  ┌──────────┐              │
│  │ Peer 1   │  │ Peer 2   │  │ Peer N   │              │
│  │ (?)      │  │ (?)      │  │ (?)      │              │
│  └──────────┘  └──────────┘  └──────────┘              │
│                                                         │
├─────────────────────────────────────────────────────────┤
│                    Trust Boundary 3                      │
│            (External — Zero Trust)                       │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐              │
│  │ Internet │  │ DNS      │  │ Build CI │              │
│  │          │  │ Seeds    │  │          │              │
│  └──────────┘  └──────────┘  └──────────┘              │
└─────────────────────────────────────────────────────────┘
```

**Trust Boundary 1 (Local Node):** Все компоненты внутри узла считаются доверенными.
Keystore зашифрован паролем пользователя. Consensus rules严格执行.

**Trust Boundary 2 (P2P Network):** Пиры могут быть враждебными. Все входящие
сообщения валидируются ДО обработки. Rate limiting и ban policy.

**Trust Boundary 3 (External):** Internet, DNS, Build CI — полностью недоверены.
Reproducible builds + cosign signatures для верификации бинарников.

---

## 2. STRIDE Categories

| Категория | Описание | Пример в Strangecoin |
|-----------|----------|---------------------|
| **Spoofing** | Подмена_identity (клиент, узел, ключ) | Eclipse attack, Sybil, replay cross-chain |
| **Tampering** | Несанкционированное изменение данных | Time-warp, nothing-at-stake, code injection |
| **Repudiation** | Отрицание совершения действия | Double-spend без доказательства, censorship |
| **Information Disclosure** | Утечка конфиденциальной информации | MEV frontrunning, key leakage, network sniffing |
| **Denial of Service** | Отказ в обслуживании | OOM attack, spam txs, invalid blocks |
| **Elevation of Privilege** | Получение неправомерных полномочий | 51% attack, validator collusion, key compromise |

---

## 3. Threat Vector Table

### 3.1 Network & Peer Attacks

---

#### V-01: Eclipse Attack

| Поле | Значение |
|------|----------|
| **ID** | V-01 |
| **Название** | Eclipse Attack |
| **STRIDE** | Spoofing / Information Disclosure |
| **Описание** | Изоляция целевого узла от честной сети. Атакующий контролирует все входящие и исходящие соединения узла, что позволяет: (1) показывать ложную цепочку, (2) предотвращать получение актуальных блоков, (3) melakukan double-spend через отставшую цепочку. |
| **Stage 0 Mitigation** | Peer discovery через seed nodes + addr gossip; min 8 outgoing + 8 incoming connections; peer diversity (разные подсети); `peer_manager` scoring. Реализовано в P13 (rate limiting), P12 (size limits). |
| **Stage 1 Amendment (BUG-S1-005, 2026-10-11)** | Per-message rate limiting enforced: каждый входящий message в `handle_connection` request-loop проходит `RateLimiter::check_class` (total + per-class bucket: GetHeaders/GetBlocks=100, ChainGossip/Other=30 за 10 s); превышение → бан + закрытие соединения. Ранее check был только на уровне TCP-коннекта — long-lived peer мог стримить неограниченный поток сообщений. |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Усилен.** (1) Multi-source bootstrap: ≥3 источников параллельно (hard-coded seed IPs + DNSSEC-validated DNS + ADDR gossip), union ≥8 peers за ≤30s (`discovery/{mod,seeds,dnssec,addr_gossip}.rs`, S2-P11) — eclipse через подмену одного источника больше не изолирует узел. (2) Peer scoring (ADR-0022): weighted 4-factor formula + ban ladder (S2-P17) — враждебные пиры деградируют и банятся. (3) Per-IP-range connection cap (IPv4 /24, IPv6 /64, `DEFAULT_MAX_PER_IP_RANGE=8`, `peer/pool.rs::count_by_ip_range`, S2-P12) — attacker не может занять все слоты одного диапазона. (4) Noise XX + Ed25519 node_id auth (S2-P07/S2-P09) — подменённый peer не может притвориться доверенным node_id (MITM → NodeId mismatch → drop). |
| **Stage** | P13 (Stage 0/1); S2-P11/S2-P12/S2-P17 (Stage 2) |
| **Residual Risk** | Низкий-средний. Ручная ротация seed-адресов (автоматическая rotation — отложена); per-IP limits неидеальны (NAT/VPN/Tor); unpinned first contact — TOFU (pinning по node_id после первого успеха). |
| **Monitoring** | Мониторинг количества активных пиров; alert при падении ниже 8 outgoing; логирование новых/потерянных соединений; ban-rate per peer; handshake-failure rate (Stage 2). |
| **Код** | `crates/strangecoin-net/src/discovery/{mod,seeds,dnssec,addr_gossip}.rs`, `peer/pool.rs` (per-IP cap), `peer/scoring.rs` + `peer/manager.rs` (ban ladder), `noise/handshake.rs` (auth) |
| **Тест** | `tests/net_peer_scoring.rs` (3: invalid-block ban, latency false-positive, persistent ban restart); `tests/net_helpers.rs` (multi-source bootstrap); `tests/net_noise_handshake.rs` (MITM drop); regression: `tests/rate_limit.rs`, `tests/network.rs` |

---

#### V-02: Partition Attack

| Поле | Значение |
|------|----------|
| **ID** | V-02 |
| **Название** | Partition Attack |
| **STRIDE** | Denial of Service |
| **Описание** | Разделение сети на несколько изолированных частей. Атакующий перехватывает или блокирует сообщения между группами узлов, создавая два или более изолированных консенсуса. |
| **Stage 0 Mitigation** | Cross-checking chain tips с multiple peers; `sync_engine` запрашивает headers у ≥3 пиров; alert при расхождении chain tip > 1 блока. |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Усилен (regression).** sync_engine ≥3 peers — без изменений (S2-P06 миграция в strangecoin-net без behavioral changes; regression `tests/sync_engine.rs` + `tests/sync_headers.rs`). Noise-транспорт (S2-P08) убирает plaintext MITM как инструмент принудительного partition: подмена/ретрай сообщений между сегментами требует possession Ed25519 node_id обеих сторон (V-24). Headers-first sync поверх encrypted сессий (S2-P19). |
| **Stage** | P13; S2-P19 (wire) |
| **Residual Risk** | Низкий-средний. Физический partition (BGP/сетевые сегментации) остаётся вне протокольного контроля; централизация seed nodes — residual (см. V-01 Stage 2). |
| **Monitoring** | Мониторинг chain tip divergence между пирами; alert при расхождении > 1; мониторинг seed node availability. |

---

#### V-03: Selfish Mining

| Поле | Значение |
|------|----------|
| **ID** | V-03 |
| **Название** | Selfish Mining |
| **STRIDE** | Information Disclosure / Elevation of Privilege |
| **Описание** | Майнер скрывает найденные блоки, публикуя их только когда другой майнер найдёт блок на той же высоте. Это позволяет: (1) увеличить долю наград, (2) выбрасывать блоки конкурентов, (3) потенциально melakukan double-spend через reorg. |
| **Stage 0 Mitigation** | `median_time_past` + cumulative work; мониторинг stale rate; alert при аномалиях (>15% stale blocks). В PoS-фазе — slashing за withholding. |
| **Stage** | Мониторинг |
| **Residual Risk** | Высокий. На Stage 0 нет finality gadget (PoS), нет slashing. Selfish mining remains profitable при >33% хешрейта. |
| **Monitoring** | Мониторинг orphan/stale block rate; alert при orphan rate > 10%; мониторинг large miner concentration (pools). |

---

#### V-04: Time-Warp Attack

| Поле | Значение |
|------|----------|
| **ID** | V-04 |
| **Название** | Time-Warp Attack |
| **STRIDE** | Tampering |
| **Описание** | Манипуляция timestamp блока для: (1) ускорения retargeting (снижение difficulty), (2) обхода MTP validation, (3) создания «warps» в timestamps для экстремальных изменений difficulty. |
| **Stage 0 Mitigation** | `median_time_past` с окном 11 блоков (P09); запрет на timestamp > now + 2 часа (P09); retargeting по реальному времени блоков (P08); clamp factor 4x (P08). |
| **Stage** | P08, P09 |
| **Residual Risk** | Низкий. MTP + max future time + clamp adequately mitigate time-warp. Остаётся minor risk: майнер может манипулировать timestamp в пределах MTP..now+2h. |
| **Monitoring** | Мониторинг timestamp drift между блоками; alert при timestamp < MTP или > now + 1h. |

---

### 3.2 Consensus & PoW Attacks

---

#### V-05: 51% Attack (PoW)

| Поле | Значение |
|------|----------|
| **ID** | V-05 |
| **Название** | 51% Attack (Double Spend) |
| **STRIDE** | Elevation of Privilege |
| **Описание** | Атакующий контролирует >50% хешрейта сети и может: (1) melakukan double-spend через reorg, (2) цenzorить транзакции, (3) предотвращать валидацию блоков других майнеров. |
| **Stage 0 Mitigation** | Monitoring of large miner concentration; alert при 51% threshold; checkpointing (weak subjectivity) для new nodes. Финальность — только через chain length (PoW). |
| **Stage** | Мониторинг |
| **Residual Risk** | Высокий (для маленьких сетей). На Stage 0 сеть маленькая, 51% attack成本低. PoS-фаза (Stage 7) решает через slashing. |
| **Monitoring** | Мониторинг hash rate distribution; alert при单一矿工 > 33%; мониторинг reorg depth > 3. |

---

#### V-06: Long-Range Attack (PoS)

| Поле | Значение |
|------|----------|
| **ID** | V-06 |
| **Название** | Long-Range Attack |
| **STRIDE** | Spoofing |
| **Описание** | Атакующий с старыми ключами (которые больше не в validator set) создает альтернативную цепочку с нуля. Поскольку stake уже не locked, nothing-at-stake не deterrent. |
| **Stage 0 Mitigation** | Weak subjectivity checkpoint (синхронизация с trusted source раз в N блоков); validator set rotation каждый epoch; slashing для nothing-at-stake. **Deferred: PoS активируется на Stage 7.** |
| **Stage** | Stage 7 |
| **Residual Risk** | N/A на Stage 0 (PoW-only). Релевантен только после PoS migration. |
| **Monitoring** | N/A на Stage 0. |

---

#### V-07: Nothing-at-Stake (PoS)

| Поле | Значение |
|------|----------|
| **ID** | V-07 |
| **Название** | Nothing-at-Stake |
| **STRIDE** | Tampering |
| **Описание** | В PoS-системе validators подписывают блоки на нескольких форках одновременно (без затрат, в отличие от PoW). Это делает finality неопределенным и позволяет long-range attacks. |
| **Stage 0 Mitigation** | Slashing condition: double-vote → loss of stake; mandatory slashing enforcement в consensus. **Deferred: PoS активируется на Stage 7.** |
| **Stage** | Stage 7 |
| **Residual Risk** | N/A на Stage 0 (PoW-only). |
| **Monitoring** | N/A на Stage 0. |

---

### 3.3 MEV (Maximal Extractable Value)

---

#### V-08: MEV Frontrunning

| Поле | Значение |
|------|----------|
| **ID** | V-08 |
| **Название** | MEV: Frontrunning |
| **STRIDE** | Information Disclosure / Elevation of Privilege |
| **Описание** | Майнер/validator видит pending tx в mempool и вставляет свою tx перед жертвой (например, DEX trade). Это: (1) извлекает value из tx жертвы, (2) создает unfair market. |
| **Stage 0 Mitigation** | Threshold encryption mempool (Stage 5): tx зашифрованы до включения в блок; commitment scheme. **Deferred: MEV mitigation на Stage 5.** |
| **Stage** | Stage 5 |
| **Residual Risk** | Высокий на Stage 0. Mempool открыт, майнеры могут видеть все pending tx. MEV extraction возможен. |
| **Monitoring** | Мониторинг timing tx в блоках; alert при подозрительных patterns (tx перед крупными trades). |

---

#### V-09: MEV Censoring

| Поле | Значение |
|------|----------|
| **ID** | V-09 |
| **Название** | MEV: Censoring |
| **STRIDE** | Denial of Service |
| **Описание** | Майнер/validator намеренно не включает определенные tx в блоки (censorship). Это нарушает liveness и может использоваться для: (1) предотвращения транзакций конкурентов, (2) извлечения MEV через censoring attack. |
| **Stage 0 Mitigation** | `mempool.broadcast` (gossip всем пирам); inclusion lists (PoS-фаза); monitoring of censoring rate. **Deferred: inclusion lists на Stage 7.** |
| **Stage** | Stage 7 (inclusion lists) |
| **Residual Risk** | Средний. На Stage 0 нет принудительных inclusion lists. Майнер может censorить tx без Detection. |
| **Monitoring** | Мониторинг time-to-inclusion для tx; alert при tx waiting > 10 blocks. |

---

#### V-10: MEV Sandwich Attack

| Поле | Значение |
|------|----------|
| **ID** | V-10 |
| **Название** | MEV: Sandwich Attack |
| **STRIDE** | Information Disclosure / Elevation of Privilege |
| **Описание** | Атакующий: (1) places buy tx перед жертвой, (2) жертва выполняет trade (цена растет), (3) атакующий places sell tx после жертвы. Чистый profit за счет price impact trade жертвы. |
| **Stage 0 Mitigation** | Threshold encryption (Stage 5); batch auctions (Stage 5+); user-side slippage protection. **Deferred: MEV mitigation на Stage 5.** |
| **Stage** | Stage 5 |
| **Residual Risk** | Высокий на Stage 0. Sandwich attacks возможны через mempool inspection. |
| **Monitoring** | Мониторинг sandwich patterns в mempool; alert при подозрительных tx sequences. |

---

### 3.4 Replay & Authentication Attacks

---

#### V-11: Cross-Chain Replay Attack

| Поле | Значение |
|------|----------|
| **ID** | V-11 |
| **Название** | Replay Attack (Cross-Chain) |
| **STRIDE** | Spoofing |
| **Описание** | Транзакция, валидная в testnet, повторяется в mainnet (или наоборот). Если формат tx одинаковый и нет chain_id, tx может быть replayed. |
| **Stage 0 Mitigation** | `chain_id` в каждой tx (P05); mainnet=1, testnet=2, regtest=3; инвариант #10: `tx.chain_id != node chain_id → reject`. |
| **Stage 1 Mitigation** | **BUG-S1-004 (2026-10-11):** `current_chain_id()` (хардкод regtest) удалён; chain_id пробрасывается из `Config.network_id` через `Blockchain::chain_id` → `Mempool::insert`, `BlockView.chain_id` → `validate_and_apply` (per-tx reject) и core `apply_block` (state-machine gate + эмиссионное расписание). Межсетевой генезис: `validate_genesis(block, chain_id)` против network-specific `EXPECTED_*_GENESIS_HASH`; тесты `tests/chain_id.rs`, `tests/genesis_key.rs`. |
| **Stage** | P05 |
| **Residual Risk** | Низкий. chain_id полностью mitigates cross-chain replay. |
| **Monitoring** | Alert при reject из-за chain_id mismatch (потенциальная атака или misconfiguration). |

---

#### V-12: Intra-Chain Replay Attack

| Поле | Значение |
|------|----------|
| **ID** | V-12 |
| **Название** | Replay Attack (Intra-Chain) |
| **STRIDE** | Spoofing |
| **Описание** | Повторение уже выполненной транзакции. Атакующий повторно отправляет signed tx, надеясь что receiver получит средства дважды. |
| **Stage 0 Mitigation** | `account.nonce` строго инкрементируется (P05); инвариант #11: `tx.nonce != account.nonce + 1 → reject`; txid = commitment (P07). |
| **Stage** | P05, P07 |
| **Residual Risk** | Низкий. Nonce enforcement + txid uniqueness полностью mitigates replay. |
| **Monitoring** | Alert при reject из-за nonce mismatch; мониторинг nonce gaps. |

---

### 3.5 Denial of Service Attacks

---

#### V-13: DoS OOM Attack

| Поле | Значение |
|------|----------|
| **ID** | V-13 |
| **Название** | DoS: OOM (Out of Memory) |
| **STRIDE** | Denial of Service |
| **Описание** | Атакующий отправляет сообщение с огромным length field (например, 10GB). Если `vec![0; length]` аллоцируется ДО проверки, узел потребляет всю память и падает (OOM kill). |
| **Stage 0 Mitigation** | Length-prefixed framing с проверкой ДО аллокации (P12); `MAX_MESSAGE_SIZE = 32MB`, `MAX_BLOCK_SIZE = 4MB`, `MAX_TX_SIZE = 256KB`; инвариант #16. **BUG-S1-006 (2026-10-11):** те же `MAX_BLOCK_SIZE`/`MAX_TX_SIZE` enforced в `block_executor::validate_and_apply` первыми проверками — validation-layer путь (`adopt_candidate`/`commit_block`/`rebuild_from_chain`) больше не обходит wire-лимиты (инвариант #7). |
| **Stage** | P12 |
| **Residual Risk** | Низкий. P12 полностью mitigates OOM через pre-allocation validation. |
| **Monitoring** | Alert при reject из-за SizeLimitExceeded; мониторинг rejected message rate. |

---

#### V-14: DoS Spam Txs

| Поле | Значение |
|------|----------|
| **ID** | V-14 |
| **Название** | DoS: Spam Transactions |
| **STRIDE** | Denial of Service |
| **Описание** | Атакующий отправляет миллионы мусорных транзакций, заполняя mempool и перегружая валидацию. Это предотвращает включение легитимных tx в блоки. |
| **Stage 0 Mitigation** | `mempool` rate limit per sender (P13); `min_relay_fee` (Stage 5); `mempool.eviction` по feerate (P14); MAX_PENDING_TXS limit (P14). |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Усилен.** Token bucket per peer + per-message-type caps (ADR-0023, S2-P16): main bucket 1000/100 tok/s + саб-бакеты (INV 100/10s, BLOCK 30/10s, TX 1000/10s); violation window (5 за 60s) → бан; production wiring в `peer/connection_loop.rs` (`check_rate` → `apply_rate_verdict` → `record_rate_violation` + `ban_peer`, persistent в network.json). Gossip-announced TX проходят тот же mempool insert (S2-P13) — спам-INV/TX фильтруется до validation. Интеграция со peer scoring (ADR-0022): rate violations снижают score → ban ladder. |
| **Stage** | P13, P14; S2-P13/S2-P16/S2-P17 (Stage 2) |
| **Residual Risk** | Низкий. Mempool cap + rate limiting + scoring adequately mitigate spam; fee=0 (до Stage 5) оставляет дешёвый spam при наличии PoW-доступа — rate limit на relay-слойе остаётся первичной линией. |
| **Monitoring** | Мониторинг mempool size; alert при > 80% capacity; rejected tx rate per peer; rate-limit ban rate (Stage 2). |
| **Код** | `crates/strangecoin-net/src/rate_limiter.rs`, `peer/connection_loop.rs:216-244`, `peer/manager.rs::apply_rate_verdict` |
| **Тест** | `tests/net_rate_limit_integration.rs::spammer_1000_inv_per_second_banned_after_five_violations_and_persists`, `::legitimate_peer_under_100_inv_per_10s_never_banned`; `rate_limiter.rs` unit; regression `tests/two_clients.rs`, `tests/rbf.rs` |

---

#### V-15: DoS Invalid Blocks

| Поле | Значение |
|------|----------|
| **ID** | V-15 |
| **Название** | DoS: Invalid Blocks |
| **STRIDE** | Denial of Service |
| **Описание** | Пиров атакует invalid блоками. Каждый invalid block требует expensive validation (signature verification, PoW check). Это перегружает CPU узла. |
| **Stage 0 Mitigation** | `peer_manager` scoring; ban после N invalid blocks; `chain_selector` не применяет блоки до валидации (P13). |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Mitigated.** Peer scoring (ADR-0022, S2-P17): `invalid_blocks_txs_sent` — доминирующий фактор (weight 0.5); weighted score < threshold → warn → temp ban 1h → persistent ban 30d; `PeerManager::record_invalid_block` + `tick_at` ban expiry; persistent баны переживают рестарт (`network.json: banned_peers`, ADR-0022 schema). Rate limiting (S2-P16) дополнительно ограничивает поток invalid-блоков до validation. Block/tx size caps (инвариант #7) + Noise framing (инвариант #16 ext) — pre-allocation reject. |
| **Stage** | P13; S2-P16/S2-P17 (Stage 2) |
| **Residual Risk** | Низкий. Ban-after-N + scoring adequately mitigate invalid block spam; false-positive path (high latency but valid) — не банится (`tests/net_peer_scoring.rs::high_latency_but_valid_peer_is_never_banned`). |
| **Monitoring** | Alert при ban; мониторинг invalid block rate per peer; scoring-distribution snapshot. |
| **Код** | `crates/strangecoin-net/src/peer/scoring.rs` (compute_score/decide, ADR-0022), `peer/manager.rs::record_invalid_block:516`, `peer/store.rs::ban_peer` |
| **Тест** | `tests/net_peer_scoring.rs::malicious_peer_banned_after_configured_invalid_block_threshold`, `::persistent_ban_survives_restart_via_network_json`; regression: `tests/block_executor.rs` (reject-матрица), `tests/sync_headers.rs` |

---

### 3.6 Network Poisoning Attacks

---

#### V-16: Eclipse via DNS Poisoning

| Поле | Значение |
|------|----------|
| **ID** | V-16 |
| **Название** | Eclipse via DNS Poisoning |
| **STRIDE** | Spoofing |
| **Описание** | Атакующий отравляет DNS-записи seed nodes, перенаправляя узлы на враждебные ноды. Это подготавливает eclipse attack (V-01). |
| **Stage 0 Mitigation** | Hard-coded seed IPs (not just DNS); DNSSEC validation; rotation of seeds. |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Усилен.** DNSSEC validation реализована (S2-P11): `DnssecResolver` (hickory-resolver `=0.26.3`, `opts.validate`) + `apply_dnssec_policy` — reject не-Secure answers; multi-source bootstrap параллельно опрашивает hard-coded IPs + DNS + ADDR gossip — отравленный DNS-источник один не изолирует узел (union ≥8 peers). |
| **Stage** | P01; S2-P11 (Stage 2) |
| **Residual Risk** | Средний-низкий. Автоматическая rotation seeds не реализована (ручная через network.json); DNSSEC полагается на доверие к root KSI; hard-coded IPs могут устареть. |
| **Monitoring** | Мониторинг seed node availability; alert при неудачных подключениях к seeds; alert на DNSSEC validation failures. |
| **Код** | `crates/strangecoin-net/src/discovery/{seeds,dnssec}.rs` |
| **Тест** | `tests/net_helpers.rs` (multi-source bootstrap determinism); discovery unit-тесты (dnssec policy, bootstrap merges) |

---

#### V-17: Sybil Attack

| Поле | Значение |
|------|----------|
| **ID** | V-17 |
| **Название** | Sybil Attack |
| **STRIDE** | Spoofing |
| **Описание** | Атакующий создает множество фейковых пиров для: (1) eclipse attack, (2) увеличения влияния на gossip, (3) перегрузки peer management. |
| **Stage 0 Mitigation** | `peer_manager` scoring; limit on connections per IP range; ban on protocol violations (P13); connection limits (max_peers config). |
| **Stage 1 Amendment (BUG-S1-005)** | Per-message ban усиливает Sybil-митигацию: сообщения каждого соединения ограничены total + per-class bucket'ами; спам-соединение банится по message rate, а не только по protocol violation. Per-IP connection limits по-прежнему gap (peer_manager не реализован). |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Mitigated (gap закрыт).** (1) Connection pool per-IP-range Sybil cap: `ConnectionPool::count_by_ip_range` (IPv4 /24, IPv6 /64), `DEFAULT_MAX_PER_IP_RANGE=8`, config `max_per_ip_range` (S2-P12, `peer/pool.rs:209`); `connect_to_peer`/`accept_inbound` отклоняют при cap. (2) Peer scoring + ban ladder (S2-P17) — сибил-набор быстро деградирует по score. (3) Token bucket + violation ban (S2-P16) — спам-соединения банятся по rate. (4) Ed25519 node_id (S2-P09) — каждый Sybil-узел требует own keypair; auth-fail rate виден в scoring. |
| **Stage** | P13; S2-P12/S2-P16/S2-P17 (Stage 2) |
| **Residual Risk** | Средний-низкий. IP-based limits не идеальны (NAT, VPN, Tor); proof-of-work для connections — отложен (Stage 6+). |
| **Monitoring** | Мониторинг connections per IP range; alert при > max_per_ip_range; Sybil-probe: множество handshake-fail с одного диапазона. |
| **Код** | `crates/strangecoin-net/src/peer/pool.rs` (count_by_ip_range), `peer/manager.rs` (DEFAULT_MAX_PER_IP_RANGE=8), `peer/scoring.rs`, `rate_limiter.rs` |
| **Тест** | `tests/net_peer_scoring.rs` (3); `tests/net_rate_limit_integration.rs` (2); pool unit-тесты (per-IP cap reject) |

---

### 3.7 Smart Contract Attacks

---

#### V-18: Reentrancy

| Поле | Значение |
|------|----------|
| **ID** | V-18 |
| **Название** | Reentrancy (Smart Contracts) |
| **STRIDE** | Tampering |
| **Описание** | Контракт вызывает сам себя (или другой контракт) до завершения текущего execution. Это позволяет: (1)多次withdraw before balance update, (2) обход checks-effects-interactions pattern. |
| **Stage 0 Mitigation** | Дизайн-митигация зафиксирован: `reentrant: bool` в `ExecutionContext`; `nonReentrant` modifier pattern; `gas_limit` enforcement. **Deferred: WASM смарт-контракты на Stage 1.5.** |
| **Stage 1.5 Amendment (S1.5-P13, S1.5-P17)** | **Mitigated.** (1) Host function `call`/`delegatecall`/`staticcall` перед входом в кадр проверяет `state.call_stack.contains(&to)`; если reentry и целевой ABI entry несёт флаг `non_reentrant` → abort `VmError::ReentrancyDetected` (`vm-wasm/src/host/calls/mod.rs:108-140`). (2) Дочерний кадр получает `ctx.reentrant = is_reentrant`. (3) Reentrancy без `non_reentrant` флага легальна и завершается (MVP: guard opt-in per entry point, не глобальный запрет). (4) Depth cap `MAX_CALL_DEPTH` = 1024 ограничивает рекурсию даже без ABI-флага. |
| **Stage** | S1.5-P13 (enforced), S1.5-P17 (e2e) |
| **Residual Risk** | Низкий. Guard opt-in: контракт без `non_reentrant` entry может reenter сам себя — это осознанное поведение (как CALL в Ethereum), защищено только depth/gas. Продакер контракта обязан помечать money-moving entry points. Cross-contract reentrancy закрыта тем же `call_stack`. |
| **Monitoring** | Мониторинг `ReentrancyDetected` reject-ов; spike → потенциальная атака на конкретный контракт или regression guard-а. |
| **Код** | `crates/strangecoin-core/src/abi/mod.rs` (`AbiEntry.non_reentrant`), `core/vm/context.rs` (`reentrant: bool`), `crates/strangecoin-vm-wasm/src/host/calls/mod.rs:108-140` (call_stack + ABI lookup), `core/vm/limits.rs::MAX_CALL_DEPTH` |
| **Тест** | vm-wasm `tests/reentrancy_and_limits.rs::self_call_with_non_reentrant_abi_is_rejected`, `::cross_contract_reentrancy_is_rejected`, `::self_call_with_non_reentrant_false_is_allowed`, `::call_depth_beyond_limit_is_rejected`; e2e `tests/vm_reentrancy_attack.rs::reentrancy_attack_end_to_end_is_rejected`, `::reentrancy_without_non_reentrant_flag_runs_and_terminates` |

---

#### V-19: Integer Overflow (Smart Contracts)

| Поле | Значение |
|------|----------|
| **ID** | V-19 |
| **Название** | Integer Overflow (Smart Contracts) |
| **STRIDE** | Tampering |
| **Описание** | Переполнение в арифметике смарт-контракта. Например, `uint256 balance = 0 - 1` → massive balance. Это позволяет: (1) создать токены из ничего, (2) обойти проверки баланса. |
| **Stage 0 Mitigation** | Дизайн: checked arithmetic (Rust default); `SafeMath`-style precompiles; gas cost for arithmetic ops. **Deferred: WASM смарт-контракты на Stage 1.5.** |
| **Stage 1.5 Amendment (S1.5-P11, S1.5-P13)** | **Mitigated.** (1) Host/native код — Rust checked/saturating arithmetic (нет unchecked переполнений вне wasmi-кадра; см. `storage_write` saturating-adds к cap). (2) Precompile `0x07 modexp` — бóльшая часть целочисленной криптографии выносится в audited dispatcher с checked length-полями (`huge_length_header_is_invalid`). (3) `MAX_CODE_SIZE` = 24 KB (24 * 1024) резон в `verify_transaction` для CreateTx (`consensus.rs:354`) — один deploy не может протащить неограниченный код. (4) i32/wasm-арифметика контракта детерминирована (wrap в wasm — consensus-safe, не host compromise). |
| **Stage** | S1.5-P11 + S1.5-P13 |
| **Residual Risk** | Низкий для host-слоя; medium для бизнес-логики контрактов (trapping-арифметика в wasm — ответственность контракт-автора, как Solidity unchecked). modexp длины ограничены gas-стоимостью. |
| **Monitoring** | Мониторинг Failed-Receipts с переполнением/trap; fuzz-таргеты S1.5-P16 (gas_metering, storage_trie) как regression. |
| **Код** | `core/vm/limits.rs::MAX_CODE_SIZE`, `core/consensus.rs:354` (CreateTx code check), `vm-wasm/src/precompiles/modexp.rs` (+ dispatcher), `vm-wasm/src/host/storage/storage_write.rs` (saturating to cap) |
| **Тест** | vm-wasm `tests/reentrancy_and_limits.rs::create_code_size_at_limit_accepted`, `::create_code_size_over_limit_rejected`; `tests/precompiles.rs::modexp_*` (10: vectors, zero exponent/modulus, padding, truncated/huge header); fuzz `fuzz/fuzz_targets/gas_metering.rs` |

---

#### V-20: Storage Exhaustion

| Поле | Значение |
|------|----------|
| **ID** | V-20 |
| **Название** | Storage Exhaustion |
| **STRIDE** | Denial of Service |
| **Описание** | Контракт заполняет весь state, делая узел недоступным. Каждый write стоит gas, но если gas limit высокий, контракт может заполнить terabytes. |
| **Stage 0 Mitigation** | Дизайн: `max_storage_per_contract`; `state_rent` (Stage 3+); gas cost for storage writes. **Deferred: WASM смарт-контракты на Stage 1.5.** |
| **Stage 1.5 Amendment (S1.5-P13, S1.5-P15)** | **Mitigated (MVP).** (1) `MAX_STORAGE_PER_CONTRACT` = 1 MB (`core/vm/limits.rs:14`); `storage_write` host function считает persisted + staged + new value и отклоняет write сверх cap (`vm-wasm/src/host/storage/storage_write.rs:47-58`) → Failed-Receipt, overlay не flush-ится. (2) Block gas limit 1M (`BLOCK_GAS_LIMIT`) ограничивает количество storage-writes в блоке (каждый write — host-call weight, ADR-0014). (3) Кап per-contract, не global — глобальный рост state ограничен числом контрактов × 1 MB × block-rate. |
| **Stage** | S1.5-P13 + S1.5-P15 |
| **Residual Risk** | Средний. Нет state rent / global state cap: спам-деплои многих контрактов по 1 MB каждый — эвристика rate-limited только gas-ом; state-растение не стягивается (rent — Stage 3+). Storage-undo/reorg — derived, не disk-DoS. |
| **Monitoring** | Мониторинг размера contract_storage map; alert при аномальном росте; Failed-Receipts с storage cap reject. |
| **Код** | `core/vm/limits.rs::MAX_STORAGE_PER_CONTRACT`, `vm-wasm/src/host/storage/storage_write.rs`, `core/state/contract_storage.rs` (overlay flush), `core/vm/gas.rs::BLOCK_GAS_LIMIT` |
| **Тест** | vm-wasm `tests/reentrancy_and_limits.rs::storage_cap_at_limit_accepted`, `::storage_cap_exceeded_rejected`; `tests/contract_storage.rs` (write > 1 MB → Failed, без flush); `tests/vm_gas_exhaustion.rs` (block gas ceiling); fuzz `fuzz/fuzz_targets/storage_trie.rs` |

---

#### V-21: Code Injection (Malicious WASM)

| Поле | Значение |
|------|----------|
| **ID** | V-21 |
| **Название** | Code Injection (Malicious WASM) |
| **STRIDE** | Tampering / Elevation of Privilege |
| **Описание** | Загрузка вредоносного WASM-модуля, который: (1) выполняет произвольный код, (2) читает/пишет state, (3) обходит gas metering. |
| **Stage 0 Mitigation** | Дизайн: wasmi sandbox (no I/O by default); host functions whitelist; gas metering prevents infinite loops. **Deferred: WASM смарт-контракты на Stage 1.5.** |
| **Stage 1.5 Amendment (S1.5-P06, S1.5-P09, S1.5-P10, S1.5-P16)** | **Mitigated.** (1) wasmi 2.0 sandbox: без fs/net/env по умолчанию; линейная память ограничена `MAX_MEMORY_PAGES` = 16 (1 MiB) через StoreLimits; value stack `MAX_STACK_HEIGHT` = 1M байт; runaway recursion → детерминированный trap. (2) Host functions — whitelist из 13 функций (никакого произвольного host access; каждая — explicit import). (3) Gas metering на каждой инструкции + host-call weights (ADR-0014); OutOfGas → детерминированное сожжение полного бюджета, код не исполняется дальше. (4) Deploy-код валидируется (`register_code_rejects_invalid_wasm`), размер ≤ `MAX_CODE_SIZE`. (5) Differential testing wasmi vs wasmtime (S1.5-P16) — детерминизм исполнения. |
| **Stage** | S1.5-P06/P09/P10/P16 |
| **Residual Risk** | Средний-низкий. wasmi — не formally verified; возможны 0-day в самом интерпретаторе (см. fuzz-таргеты S1.5-P16 как continuous regression). Бизнес-логика контрактов (кража средств по ABI) — вне sandbox-митигаций (audit контрактов — экосистема Stage 4+). |
| **Monitoring** | Мониторинг trap/OutOfGas rate per contract; fuzz CI (`fuzz-canonical-decode` + vm-таргеты); alert на wasmi panics (не должны случаться — crash = security bug). |
| **Код** | `crates/strangecoin-vm-wasm/src/lib.rs` (WasmiExecutor, StoreLimits, engine config), `core/vm/limits.rs`, `vm-wasm/src/host/mod.rs` (13 imports), `core/consensus.rs:354` (MAX_CODE_SIZE), `vm-wasm/gas.rs` (instruction metering) |
| **Тест** | vm-wasm `tests/reentrancy_and_limits.rs::memory_declaration_over_limit_rejected`, `::memory_grow_beyond_limit_traps_out_of_memory`, `::runaway_recursion_hits_stack_limit`, `::call_depth_beyond_limit_is_rejected`; `tests/events_and_receipts.rs::register_code_rejects_invalid_wasm`; `tests/gas_metering.rs`; fuzz `fuzz/fuzz_targets/{host_functions,differential_wasmi_vs_wasmtime}.rs` |

---

### 3.8 Build & Supply Chain Attacks

---

#### V-22: Compromised Build

| Поле | Значение |
|------|----------|
| **ID** | V-22 |
| **Название** | Compromised Build |
| **STRIDE** | Tampering |
| **Описание** | Зловредный binary, скомпрометированный на этапе сборки. Атакующий: (1) подменяет исходники в repo, (2) inject backdoor в CI, (3) публикует compromised binary как «официальный». |
| **Stage 0 Mitigation** | Reproducible builds (P24); cosign/sigstore signatures; SLSA provenance; deterministic build flags (`RUSTFLAGS="--remap-path-prefix"`). |
| **Stage** | P24 |
| **Residual Risk** | Низкий. Reproducible builds + cosign adequately mitigate build compromise. |
| **Monitoring** | Мониторинг CI pipeline failures; alert при unexpected build outputs. |

---

#### V-23: Key Compromise

| Поле | Значение |
|------|----------|
| **ID** | V-23 |
| **Название** | Key Compromise |
| **STRIDE** | Elevation of Privilege |
| **Описание** | Украденный private key позволяет: (1) подписывать транзакции от имени жертвы, (2) контролировать funds, (3) potential double-spend через reorg с скомпрометированным ключом. |
| **Stage 0 Mitigation** | Keystore AES-256-GCM + PBKDF2 (≥210k iters) (P04); hardware wallet support (Ledger) — Stage 2. Account Abstraction (social recovery, multisig) — Stage 5. |
| **Stage** | P04 (keystore), Stage 5 (AA), Stage 2 (Ledger) |
| **Residual Risk** | Средний. На Stage 0 keystore зашифрован, но: (1) пароль может быть weak, (2) нет social recovery, (3) нет hardware wallet. |
| **Monitoring** | Мониторинг unusual tx patterns (large amounts, new addresses); alert при tx с нового адреса. |

---

#### V-24: Network MITM

| Поле | Значение |
|------|----------|
| **ID** | V-24 |
| **Название** | Network MITM (Man-in-the-Middle) |
| **STRIDE** | Spoofing / Information Disclosure |
| **Описание** | Перехват TCP трафика между узлами. Атакующий может: (1) читать все сообщения (gossip, tx, blocks), (2) модифицировать сообщения, (3) подменять пиры. |
| **Stage 0 Mitigation** | Noise Protocol Framework (Stage 2) — handshake XX, ephemeral keys, forward secrecy. **На Stage 0: plaintext TCP, нет encryption.** |
| **Stage 2 Amendment (S2-P23, 2026-10-29)** | **Mitigated (S2-P07/S2-P08/S2-P09, ADR-0020).** (1) Noise XX handshake (`snow =0.10.0`): mutual auth без PKI, 3 round trips, static X25519-ключи; эфемерные ключи — forward secrecy (`noise/handshake.rs`; детерминированный вывод из long-term seed через HKDF — `noise/ephemeral.rs`, чек-лист детерминизма). (2) Transport: ChaCha20-Poly1305 AEAD framing (`encrypt_frame`/`decrypt_frame`, `MAX_MESSAGE_SIZE` до аллокации), monotonic nonces + `NoiseError::Replay` anti-replay, rekey primitive (`noise/transport.rs`). (3) Ed25519 node identity: `NodeId = blake3(pubkey)`, auth blob `[pubkey||sig]` в rounds 2/3, `into_transport → (NoiseTransport, NodeId)` (`noise/auth.rs`); MITM со своими ключами → NodeId mismatch → drop. (4) Единый транспорт = Noise (S2-P19): plaintext-путь монолита удалён — Stage 1.5 plaintext-клиенты несовместимы до тега `v2.0.0-stage2`. |
| **Stage** | Stage 2 (S2-P07, S2-P08, S2-P09, S2-P19) |
| **Residual Risk** | Низкий. (1) Unpinned first contact — TOFU: unpinned handshake принимается как unverified (`tests/net_noise_handshake.rs::unpinned_first_contact_is_accepted_as_unverified`), pinning — по node_id после первого успеха; opportunistic MITM на первой встрече возможен (как Bitcoin bloom-era peer exchange). (2) Ephemeral-ключи выводятся из long-term seed (reproducibility, §Determinism) — компрометация seed раскрывает записанные сессии этого узла (trade-off зафиксирован S2-P09). (3) snow — не formally verified; version pinned (`=0.10.0`). |
| **Monitoring** | Handshake-failure rate; NodeId mismatch drops; unexpected disconnects; alert на Replay-детекты (potential replay attack or nonce desync). |
| **Код** | `crates/strangecoin-net/src/noise/{handshake,transport,auth,ephemeral}.rs`, `protocol.rs::encrypt_frame:427`/`decrypt_frame:471`, `peer/manager.rs::connect_to_peer`/`accept_inbound` |
| **Тест** | `tests/net_noise_handshake.rs` (4: two-node roundtrip, `mitm_with_own_keys_is_dropped_on_node_id_mismatch`, unpinned-TOFU, transport pair); crate unit-тесты handshake/transport/auth; fuzz `fuzz/fuzz_targets/noise_handshake.rs` (S2-P21; CI-side) |

---

### 3.9 Validator Attacks (PoS)

---

#### V-25: Validator Collusion

| Поле | Значение |
|------|----------|
| **ID** | V-25 |
| **Название** | Validator Collusion |
| **STRIDE** | Elevation of Privilege |
| **Описание** | Validators сговариваются для: (1) double-spend через coordinated reorg, (2) censorship attacks, (3) MEV extraction через collusion. |
| **Stage 0 Mitigation** | Max stake per validator (5% от total); random validator selection; slashing conditions; whistleblower rewards. **Deferred: PoS на Stage 7.** |
| **Stage** | Stage 7 |
| **Residual Risk** | N/A на Stage 0 (PoW-only). |
| **Monitoring** | N/A на Stage 0. |

---

## 4. Additional Stage 0/1-Specific Vectors

Помимо 25 основных векторов из ARCHITECT3.md §6,以下是在 Stage 0/1 специфичные векторы. Подсекция 4.10 добавлена в S1-P21 (векторы поверхностей Stage 1).

---

#### V-26: Testnet Low-Difficulty → 51% Attack

| Поле | Значение |
|------|----------|
| **ID** | V-26 |
| **Название** | Testnet Low-Difficulty Attack |
| **STRIDE** | Elevation of Privilege |
| **Описание** | Testnet использует низкий difficulty для быстрого блока. Атакующий может легко получить >50% хешрейта на testnet и: (1) переписать историю, (2) double-spend testnet funds, (3) потенциально отправить скомпрометированные блоки в mainnet (если chain_id не проверяется). |
| **Stage 0 Mitigation** | chain_id separation (P05: testnet=2, mainnet=1); nodes reject blocks с wrong chain_id; testnet faucet для distribution. |
| **Stage** | P05 |
| **Residual Risk** | Средний (testnet-only). chain_id isolation защищает mainnet от cross-network contamination, но low testnet difficulty позволяет >50% rewrite истории testnet (double-spend testnet funds). **Obligation: testnet difficulty retarget hardening — фиксируется SCIP, activation height post-mainnet-freeze; mainnet — Stage 6 external audit; testnet residual accepted до retarget fix** (закрывает BUG-S0-033). |
| **Monitoring** | Мониторинг chain_id в rejected blocks; alert при аномалиях. |

---

#### V-27: Keystore File Theft

| Поле | Значение |
|------|----------|
| **ID** | V-27 |
| **Название** | Keystore File Theft |
| **STRIDE** | Information Disclosure |
| **Описание** | Физический доступ к machine → кража keystore файла. Если пароль weak, атакующий может brute-force и получить private key. |
| **Stage 0 Mitigation** | Keystore AES-256-GCM + PBKDF2 (≥210k iters) (P04); пароль через env var (P15); never в config. |
| **Stage** | P04, P15 |
| **Residual Risk** | Средний. Если пароль weak, brute-force возможен. Hardware wallet (Stage 2) решает. |
| **Monitoring** | Мониторинг failed decrypt attempts; lockout после N failures. |

---

#### V-28: Config File Leakage

| Поле | Значение |
|------|----------|
| **ID** | V-28 |
| **Название** | Config File Leakage |
| **STRIDE** | Information Disclosure |
| **Описание** | Конфигурационные файлы содержат: (1) network topology, (2) listen addresses, (3) potentially sensitive paths. Утечка помогает атакующему спланировать targeted attack. |
| **Stage 0 Mitigation** | config.toml содержит только non-secret parameters (P15); keystore secrets в отдельных зашифрованных файлах; .gitignore для sensitive files. |
| **Stage** | P15 |
| **Residual Risk** | Низкий. Config не содержит secrets, только operational parameters. |
| **Monitoring** | Мониторинг git operations; alert при commit sensitive files. |

---

#### V-29: Genesis Manipulation

| Поле | Значение |
|------|----------|
| **ID** | V-29 |
| **Название** | Genesis Manipulation |
| **STRIDE** | Tampering |
| **Описание** | Подмена genesis.json или EXPECTED_GENESIS_HASH. Атакующий: (1) меняет genesis block, (2) подменяет initial holder, (3) перезапускает сеть с alternative genesis. |
| **Stage 0 Mitigation** | EXPECTED_GENESIS_HASH в consensus.rs (P10); validate_genesis() проверяет hash при старте; узел отказывается стартовать при mismatch; regtest genesis без hash check. |
| **Stage** | P10 |
| **Residual Risk** | Низкий. Genesis validation adequately mitigates manipulation. |
| **Monitoring** | Alert при GenesisMismatch ( potential attack or misconfiguration). |

---

#### V-30: Nonce Manipulation

| Поле | Значение |
|------|----------|
| **ID** | V-30 |
| **Название** | Nonce Manipulation |
| **STRIDE** | Tampering |
| **Описание** | Попытка отправить tx с nonce, который: (1) уже использован (replay), (2) слишком далеко вперед (gap), (3) не соответствует account state. |
| **Stage 0 Mitigation** | Nonce validation в add_transaction (P05): `tx.nonce != account.nonce + 1 → reject`; mempool nonce tracking (P14). |
| **Stage** | P05, P14 |
| **Residual Risk** | Низкий. Strict nonce enforcement adequately mitigates manipulation. |
| **Monitoring** | Мониторинг rejected tx по nonce; alert при аномалиях. |

---

#### V-31: Genesis Key from Public String

| Поле | Значение |
|------|----------|
| **ID** | V-31 |
| **Название** | Genesis Key Derived from Public String |
| **STRIDE** | Elevation of Privilege / Information Disclosure |
| **Описание** | Приватный ключ генезисного холдера 1 000 000 000 монет выводился хэшированием публичной строки `"strangecoin-genesis-seed-2026"` (функция `genesis_keypair()` в `src/consensus/mod.rs`). Любой, кто видел исходный код/git history, воспроизводил ключ и мог потратить генезисные средства. |
| **Stage 0 Mitigation** | Осознанный компромисс для Stage 0/testnet. Комментарий в коде: «Real offline key will be used before mainnet freeze». На testnet/regtest генезисные средства не имеют реальной ценности. |
| **Mitigation (закрыто S1.5-P01 / BUG-S0-015)** | `genesis_keypair()` и seed-строка **удалены** из `src/consensus/mod.rs`; `genesis.json` содержит только `initial_holder_pubkey`. SCIP-0001 (`docs/SCIP/scip-0001-genesis-key-replacement.md`) фиксирует offline-ключ как обязательный gate до mainnet freeze. Тест `tests/genesis_key.rs`: genesis валидируется по `EXPECTED_GENESIS_HASH` без секрета в коде + regression-guard на seed-строку. |
| **Stage** | Pre-mainnet (SCIP-0001) |
| **Residual Risk** | **Высокий** для любой публичной цепочки, запущенной с текущим testnet-генезисом. Residual: genesis key derived from `"strangecoin-genesis-seed-2026"`; **BURNED** (pubkey остался в testnet `genesis.json`); replacement via **SCIP-0001 mandatory before block 1 of mainnet**. Код больше не хранит секрет; замена ключа — операционный шаг (offline key → новый pubkey → новый `EXPECTED_GENESIS_HASH`). Offline-keygen tooling готов (2026-10-14, BUG-S1-015): `examples/generate_offline_genesis_key.rs` — исполнение ops-gate остаётся human action на air-gapped машине. |
| **Monitoring** | Мониторинг genesis-транзакций в mainnet; alert на любой mainnet-запуск без SCIP-0001-подписи. |

---

#### V-32: Grant Blocks in Consensus Path

| Поле | Значение |
|------|----------|
| **ID** | V-32 |
| **Название** | Grant Blocks Bypass Consensus Rules |
| **STRIDE** | Elevation of Privilege / Tampering |
| **Описание** | Механизм `create_grant_block` (первичная эмиссия: 10000 монет «initial_wallet_address» первому кошельку) — это `is_coinbase: true` без подписи, прямая мутация `balances` в обход mempool и эмиссионных правил. В Stage 0 `validate_chain` содержал захардкоженное исключение `block.index != 1`, а magic-строки `"genesis"`/`"coinbase"` в sender пропускали проверку баланса. |
| **Mitigation (закрыто S1-P01)** | Флаг `allow_grant_blocks` (default = false, true допустим только для regtest/легаси-миграций). При false: блок №1 валидируется по общим правилам (coinbase ≤ block_reward_at_height), magic-строки в sender → reject, grant-вызов → typed error `GrantBlocksDisabled`. Генезис по-прежнему валидируется по `EXPECTED_GENESIS_HASH`. Commit `cb0ac1a`. |
| **Stage** | S1-P01 (закрыт) |
| **Residual Risk** | Низкий. Консенсусный обход исключён при выключенном флаге. Остаток: флаг должен оставаться false на mainnet/testnet — операционная ответственность, не код. Легаси-миграции БД — отдельный путь (не консенсусный). |
| **Monitoring** | Мониторинг coinbase-транзакций с amount > block_reward_at_height; alert; лог GrantBlocksDisabled. |

---

#### V-33: Release Pipeline Never Executed

| Поле | Значение |
|------|----------|
| **ID** | V-33 |
| **Название** | Release Pipeline Never Run — Artifacts Non-Reproducible |
| **STRIDE** | Tampering |
| **Описание** | `.github/workflows/release.yml` содержал дефекты (build-job не объявлял `outputs.hashes`, 5 таргетов вместо 6) и ни разу не запускался (нет тегов `v*` в GitHub Actions). Артефакты reproducible builds (cosign, SLSA provenance) существовали только на бумаге. |
| **Mitigation** | Workflow исправлен в D03 (commit `60e1840`): добавлен job `aggregate-hashes` для SLSA subject, 6-й таргет `aarch64-pc-windows-msvc`. Pre-flight фиксы BUG-S1-001 (commit `a830c51`, 2026-10-10): коллизия `hash.txt` в aggregate (merge-multiple removed), `base64-subjects` по контракту SLSA-генератора, `RUSTFLAGS` expression expansion (неэкспандируемый `$GITHUB_WORKSPACE` был silent no-op), ретированный `macos-13` → `macos-latest`, публикация `SHA256SUMS.txt`. |
| **Stage** | D03 (workflow fix) → **closed BUG-S1-001 (2026-10-10)** |
| **Residual Risk** | **Низкий.** Закрыто первым запуском: тег `v0.0.1-rc1` → run https://github.com/Reider85/strangecoin/actions/runs/38071514479 green (6/6 builds + aggregate + sign + SLSA + release, 31 asset). Независимая верификация: SHA256-сверка windows/linux x86_64 = MATCH; `cosign verify-blob` = `Verified OK`; `slsa-verifier` = `PASSED` @ commit `a830c51`. Evidence: `docs/security/REPRODUCIBLE_BUILDS.md` §Verified Release Runs. |
| **Monitoring** | Мониторинг GitHub Actions после каждого `v*`-тега; alert при failures/pipeline anomalies; сверять `SHA256SUMS.txt` при выпуске. |

---

## 5. Additional Stage 1-Specific Vectors

Добавлено в S1-P21 (DoD Stage 1: «threat model актуализирован, если Stage добавляет новые attack vectors»). Нумерация продолжает V-33. Каждый вектор: Mitigation → промпт S1-PXX → код → тест; Residual Risk и Monitoring заполнены.

---

#### V-34: Headers-First Poisoning

| Поле | Значение |
|------|----------|
| **ID** | V-34 |
| **Название** | Headers-First Poisoning |
| **STRIDE** | Tampering / Denial of Service |
| **Описание** | Заголовки принимаются до тел блоков. Атакующий шлёт поток фальшивых заголовков (с валидным PoW-«островом» или без) для: (1) захвата выбора вершины через подделанный cumulative work, (2) исчерпания ресурсов узла валидацией мусорных заголовков, (3) отравления header-cache. |
| **Mitigation** | PoW-проверка каждого заголовка (`validate_header_pow`: declared-hash + PoW) до включения в cache; проверка parent linkage и index continuity — `HeaderCache` останавливается на первом невалидном заголовке (bad header никогда не доходит до tip selection); выбор вершины по cumulative work через chain_selector; batch-лимиты `MAX_HEADERS_BATCH=2000`/`MAX_BLOCKS_BATCH=128` + size-checks до аллокации (инварианты #7/#16); rate limiter + ban по пире; полный `validate_chain` для тел блоков не ослаблен (заголовки только прокладывают маршрут). |
| **Stage** | S1-P16 |
| **Residual Risk** | Низкий/средний. PoW-проверка заголовков стоит CPU — при very-low difficulty (regtest) flood возможен, но rate limiter + ban ограничивают. Noise Protocol (Stage 2) усилит аутентификацию пиров. Cumulative work считается на заголовках — при компромете майнера >50% вектор деградирует в 51% attack (V-05). |
| **Monitoring** | Мониторинг rejected headers rate per peer; alert при всплеске; chain tip divergence > 1 блока (partition indicator). |
| **Код** | `src/network/sync.rs` (HeaderCache, plan_best_branch, sync_headers_first), `src/network/protocol.rs` (4 сообщения), `crates/strangecoin-core/src/consensus.rs` (validate_header_pow, cumulative_work_headers) |
| **Тест** | `tests/sync_headers.rs::new_node_syncs_20_blocks_via_headers_first`, `::equal_chain_reports_nothing_better`, `::longer_fork_resolved_via_headers_first` |

---

#### V-35: State Root Manipulation

| Поле | Значение |
|------|----------|
| **ID** | V-35 |
| **Название** | State Root Manipulation |
| **STRIDE** | Tampering |
| **Описание** | `block.state_root` (SMT, ADR-0006 amended) коммитит post-state. Атакующий: (1) подделывает state_root в блоке (взломанный или невалидный корень), (2) пытается провести блок с корнем, не соответствующим применённому state, (3) ~~эксплуатирует опциональный «zero root = no commitment» для обхода проверок~~ — **закрыто BUG-S1-002 (SCIP-0002, 2026-10-11)**. |
| **Mitigation** | Инвариант №19 enforce: `root_after(parent_state, block, allow_zero_state_root) == block.state_root`, иначе typed error `StateRootMismatch` → reject; apply_block детерминирован (канонический порядок tx); zero state_root отвергается на mainnet/testnet **без opt-out** (config-gate: `allow_zero_state_root=true` вне regtest — config error); genesis (index 0) освобождён; legacy regtest opt-in — network-aware default `Config.allow_zero_state_root` (SCIP-0002); mine/grant-пути коммитят реальный корень. |
| **Stage** | S1-P06 (ADR-0006), enforced в S1-P12 block_executor; zero-root opt-out closed BUG-S1-002 (SCIP-0002) |
| **Residual Risk** | Низкий. Mainnet/testnet: commitment обязателен, обхода нет. Regtest opt-in — только developer-среда без реальной ценности. Stateless post-root-проверка (light/SPV) **закрыта BUG-S1-003 (2026-10-11)** — `verify_block_stateless` пересчитывает и сверяет post-root (V-36). |
| **Monitoring** | Мониторинг StateRootMismatch reject rate; alert при всплеске (potential attack или desync). |
| **Код** | `crates/strangecoin-core/src/state/sparse_merkle.rs`, `state/mod.rs` (root_after), `src/blockchain/block_executor.rs`, `src/config.rs` (allow_zero_state_root gate) |
| **Тест** | `tests/state_root.rs::tampered_state_root_is_rejected_by_the_second_node`, `::committed_state_root_chain_passes_on_a_second_node`, `::zero_state_root_chain_rejected_without_the_opt_in_flag`, `::grant_and_mined_blocks_commit_real_state_roots`; core `tests/state_root.rs::tamper_state_root_rejected`, `::zero_state_root_rejected_without_opt_in`, `::genesis_zero_state_root_is_always_tolerated`, `::proptest_root_consistent`; `tests/block_executor.rs::rejects_state_root_that_does_not_match_the_applied_state`, `::rejects_zero_state_root_when_commitment_required`, `::accepts_zero_state_root_with_opt_in_flag`; `src/config.rs` unit-тесты network-aware default + mainnet reject |

---

#### V-36: Witness Spoofing

| Поле | Значение |
|------|----------|
| **ID** | V-36 |
| **Название** | Witness Spoofing |
| **STRIDE** | Tampering / Spoofing |
| **Описание** | StateWitness (пробы SMT для затронутых адресов) позволяет верифицировать блок без полного state. Атакующий: (1) подделывает значения балансов/nonce в witness, (2) подставляет witness с неверными адресами, (3) манипулирует parent root в stateless-проверке, (4) ~~подставляет произвольный `state_root` в заголовке при корректных pre-proofs~~ — **закрыто BUG-S1-003 (2026-10-11)**, (5) ~~коммитит post-root с тихо изменённым untouched-аккаунтом~~ — **закрыто BUG-S1-003**. |
| **Mitigation** | `verify_block_stateless(parent_state_root, block, witness)` пересчитывает post-state-root из parent root + witness + блока: pre-proofs проверяются против parent root, block применяется к partial state, затем `SparseMerkleTrie::root_after_updates` (mulproof update: seed frontier из proofs → overwrite leaves → bottom-up recompute) re-derive post-root и сравнивает с `block.state_root` → typed `PostStateRootMismatch` → reject; untouched-листы сохраняют pre-хеши, привязанные к parent root — разойтись без поломки pre-proof нельзя. Witness обязан покрывать все touched-адреса (`Err(WitnessVerificationFailed)`). Genesis-exempt (`index == 0 && state_root == [0;32]`) зеркалит `root_after`/SCIP-0002. Tamper-тесты на уровне ядра; minimality: witness не содержит лишних адресов (регрессионный критерий). Full-node валидация продолжает работать по полному state (не ослаблена). |
| **Stage** | S1-P07 (+ закрытие residual BUG-S1-003, 2026-10-11) |
| **Residual Risk** | Низкий. Пересчёт полный (произвольный state_root и untouched-дивергенция закрыты). Остаточный риск Stage 2+: witness API ещё не в сетевом протоколе — спуфинг материализуется только когда light-клиенты начнут принимать witness по сети (Noise + аутентификация full-node). Prover-сторона полагается на полный pre-state — компромет full-node может выдать невалидный witness, но light-client его отклонит по post-root mismatch. |
| **Monitoring** | N/A на Stage 1 (нет wire-протокола witness). Мониторинг — при введении witness-сообщений в Stage 2+. |
| **Код** | `crates/strangecoin-core/src/state/witness.rs` (`verify_block_stateless`), `state/sparse_merkle.rs` (`root_after_updates`) |
| **Тест** | `crates/strangecoin-core/tests/witness.rs::tampered_balance_rejected`, `::proptest_tamper_detected`, `::wrong_parent_root_rejected`, `::witness_contains_only_touched_addresses`, `::forged_state_root_rejected`, `::untouched_account_tamper_in_post_commitment_rejected`, `::zero_state_root_on_non_genesis_rejected`, `::missing_touched_address_rejected`, `::genesis_zero_state_root_is_tolerated`, `::proptest_forged_state_root_rejected`; core `sparse_merkle.rs` unit `root_after_updates_*` + proptest |

---

#### V-37: Tx Root Manipulation

| Поле | Значение |
|------|----------|
| **ID** | V-37 |
| **Название** | Tx Root Manipulation |
| **STRIDE** | Tampering |
| **Описание** | `block.tx_root` (merkle root транзакций) — SPV-коммитмент. Атакующий: (1) подменяет список tx в блоке, оставив неверный tx_root, (2) подделывает tx_root под чужой набор tx, (3) манипулирует порядком tx для divergent root. |
| **Mitigation** | Enforce: `merkle_root(txids блока) == block.tx_root`, иначе `TxRootMismatch` → reject; merkle детерминирован (blake3-пары, дублирование последнего при нечётности, канонический порядок tx — тот же, что в сериализации); tamper-тесты; property-тесты (чёт/нечёт, перестановка → другой root, но оба валидны при пересчёте). |
| **Stage** | S1-P08 |
| **Residual Risk** | Низкий. Коммитмент обязателен в заголовке (format_version bump, mainnet не запущен — миграция бесплатна). Residual связан с SPV-клиентами Stage 2+ (не проверяют PoW достаточно глубоко). |
| **Monitoring** | Мониторинг TxRootMismatch reject rate; alert при аномалиях. |
| **Код** | `crates/strangecoin-core/src/serialize.rs` (merkle_root, compute_tx_root), `src/blockchain/block_executor.rs` (проверка) |
| **Тест** | `crates/strangecoin-core/tests/merkle.rs::empty_txids_returns_zero`, `::single_txid_duplicated`, `::two_txids_pair_hash`, `::three_txids_odd_duplication`, `::seven_txids_multi_level`, `::proptest_deterministic_root`; `tests/block_executor.rs::rejects_wrong_tx_root` |

---

#### V-38: Consensus Version Downgrade

| Поле | Значение |
|------|----------|
| **ID** | V-38 |
| **Название** | Consensus Version Downgrade |
| **STRIDE** | Tampering / Elevation of Privilege |
| **Описание** | `block.consensus_version` определяет набор правил. Атакующий: (1) шлёт блоки с устаревшей версией, чтобы обойти новые правила (downgrade attack), (2) шлёт будущую версию, чтобы обрушить валидацию узлов со старым кодом, (3) манипулирует activation height через SCIP. |
| **Mitigation** | `validate_chain` проверяет `block.consensus_version` против `current_consensus_rules(height)` — версия ниже активной → reject; SCIP skeleton (governance/scip.rs): activation height, backward compatibility (старые узлы принимают блоки до activation, после — отвергают); единый источник `CURRENT_CONSENSUS_VERSION`; dummy-правило с enforce-тестом по высоте. |
| **Stage** | S1-P05 |
| **Residual Risk** | Низкий. Механизм работает; контентных SCIP пока нет (mainnet не запущен). Residual: при будущих активациях — социальная координация апгрейда (hard fork window). TLA+ spec не моделирует version switching (см. §7). |
| **Monitoring** | Мониторинг consensus_version reject rate; alert при reject на testnet/mainnet (возможен downgrade-попытка или misconfigured peer). |
| **Код** | `crates/strangecoin-core/src/governance/scip.rs`, `consensus.rs` (CURRENT_CONSENSUS_VERSION), `src/blockchain/consensus_manager.rs` |
| **Тест** | `tests/consensus_version.rs::stale_consensus_version_rejected`, `::future_consensus_version_rejected`, `::correct_consensus_version_accepted`; `tests/block_executor.rs::rejects_stale_consensus_version` |

---

#### V-39: Network Downgrade / Confusion

| Поле | Значение |
|------|----------|
| **ID** | V-39 |
| **Название** | Network Downgrade / Confusion |
| **STRIDE** | Spoofing |
| **Описание** | Узел regtest теоретически может соединиться с узлом другой сети и получить «валидный» для себя мусор. Атакующий: (1) подставляет HELLO с чужим network_id, (2) мешает handshake для downgrade на более слабую сеть, (3) путает chain_id транзакций с чужой сетью (replay). |
| **Mitigation** | `network_id` в genesis.json и в HELLO-сообщении; при handshake сверяет со своей сетью: mismatch → disconnect + ban + warn-лог, ДО обработки любых других данных; chain_id == network_id из единого источника констант (core::consensus: mainnet=1, testnet=2, regtest=3); EXPECTED_GENESIS_HASH обновлён per network. |
| **Stage** | S1-P14 (+ константы из S1-P03/S1-P05) |
| **Residual Risk** | Низкий. Изоляция протокольная и на уровне генезиса. Residual: plaintext TCP (Stage 2 Noise) — MITM может подменить DNS/список seeds (V-16), но не network_id валидного HELLO без компромета endpoints. |
| **Monitoring** | Мониторинг HELLO network_id mismatch rate; alert при всплеске (recon или misconfiguration). |
| **Код** | `genesis.json` (network_id), `src/network/protocol.rs` (HELLO + проверка), `crates/strangecoin-core/src/consensus.rs` (CHAIN_ID-константы) |
| **Тест** | `tests/network_id.rs::foreign_network_id_is_rejected_and_banned`; связность chain_id/network_id — proptest `crates/strangecoin-core/tests/consensus_proptest.rs::chain_id_validation` |

---

#### V-40: RBF Fee-War DoS

| Поле | Значение |
|------|----------|
| **ID** | V-40 |
| **Название** | RBF Fee-War DoS |
| **STRIDE** | Denial of Service |
| **Описание** | Mempool RBF (replace-by-fee): атакующий шлёт бесконечные замены tx (один sender + nonce), чтобы: (1) сжигать CPU на re-validation, (2) вытеснять чужие tx из mempool, (3) провоцировать fee-war, (4) через RBF попытаться открыть double-spend (замена не-найденной tx). |
| **Mitigation** | Детерминированные правила: feerate = fee/weight (пока fee=0 → proxy 1/serialized_len); замена только если new feerate ≥ old × (1 + `RBF_MIN_DELTA`); `MAX_RBF_REPLACEMENTS` (анти-DoS лимит цепочки замен); все insert-проверки обязательны при замене; nonce-правило приоритетнее RBF (RBF не открывает двойную трату); анонс `TxRejected { reason: Replaced }` через EventBus. |
| **Stage** | S1-P17 |
| **Residual Risk** | Низкий. Лимиты + feerate-delta ограничивают fee-war; real fee market (EIP-1559) — Stage 5. При fee=0 feerate — прокси по размеру: спам одинаковых tx возможен, но ограничен MAX_PENDING_TXS + rate limiter. |
| **Monitoring** | Мониторинг RBF replacement rate per sender; alert при аномальном количестве замен; mempool size > 80%. |
| **Код** | `src/mempool/mod.rs` (feerate, find_replaceable, RBF_MIN_DELTA, MAX_RBF_REPLACEMENTS) |
| **Тест** | `tests/rbf.rs::rbf_replacement_emits_tx_rejected`, `::rbf_replacement_with_lower_feerate_rejected`, `::rbf_replacement_chain_is_limited`, `::rbf_replacement_evicts_dependencies`, `::rbf_replacement_is_what_gets_mined`; `tests/double_spend.rs` green (регрессий нет) |

---

#### V-41: SyncEngine Inbox Flooding

| Поле | Значение |
|------|----------|
| **ID** | V-41 |
| **Название** | SyncEngine Inbox Flooding |
| **STRIDE** | Denial of Service |
| **Описание** | SyncEngine — единственный validate→apply→announce; входящие блоки/заголовки/tx идут через inbox (mpsc). Атакующий: (1) переполняет inbox дубликатами/мусором, (2) флудит BLOCKS, чтобы HEADERS легитимных пиров задерживались, (3) давит на single-consumer порядок для лагов. |
| **Mitigation** | Bounded inbox (backpressure); single-consumer строго последовательная обработка (детерминизм); приоритет: дубликаты дропаются, спамеры банятся через rate limiter, HEADERS обрабатываются до BLOCKS того же пира; network-обработчики только кладут в inbox (никаких прямых вызовов blockchain — rg-аудит чистый); lane separation (full pull lane / inbound lane) с ban на переполнение. |
| **Stage** | S1-P18 (ADR-0010) |
| **Residual Risk** | Низкий/средний. Bounded + ban ограничивают флуд; при недобросовестных пирах с высоким rate legit-блоки могут задерживаться до rate-limit окна. Gossip-оптимизации (Erlay) — Stage 2. |
| **Monitoring** | Мониторинг inbox full / dropped events; alert при частых переполнениях; ban rate per peer. |
| **Код** | `src/network/sync_engine.rs`, `src/network/mod.rs` (только inbox), `src/network/sync.rs` |
| **Тест** | `tests/sync_engine.rs::concurrent_candidates_race_through_one_engine`; unit-тесты `src/network/sync_engine.rs::duplicate_candidate_is_dropped_at_the_inbox`, `::full_pull_lane_drops_without_ban`, `::full_inbound_lane_bans_the_producer`, `::headers_lane_is_separate_from_blocks`; `tests/network.rs::real_network_fast_registration_race` |

---

#### V-42: HRP Confusion

| Поле | Значение |
|------|----------|
| **ID** | V-42 |
| **Название** | HRP Confusion (Cross-Network Address) |
| **STRIDE** | Spoofing |
| **Описание** | Перевод средств между сетями по человеческому фактору: пользователь копирует адрес regtest (rsc1...) и отправляет mainnet-средства, или вставляет битый адрес без контрольной суммы (Stage 0: base64-pubkey без checksum — ARCHITECT2 §1.1 №6). Спуфинг: подделка адреса в UI/клипборде без визуального отличия сетей. |
| **Mitigation** | bech32 с HRP, несущим network: `sc1`/`tsc1`/`rsc1` (mainnet/testnet/regtest); checksum ошибки → typed error; чужой HRP → Err; все точки создания адреса (wallet, GUI, CLI, genesis) переведены на encode_address(pubkey, network_id); base64-pubkey-адресов выведены из кода; миграция legacy-DB — пересчёт адреса из pubkey. |
| **Stage** | S1-P15 |
| **Residual Risk** | Низкий. Checksum + HRP закрывают случайные ошибки. Residual: пользователь может намеренно/ошибочно ввести валидный HRP другой сети — UI должен визуально отличать префиксы (требование к GUI Stage 2+). |
| **Monitoring** | Мониторинг reject из-за HRP/checksum mismatch; alert при систематических ошибках (potential UX issue или адрес-спуфинг). |
| **Код** | `crates/strangecoin-core/src/address.rs` (encode_address/decode_address, bech32::Hrp), `src/address.rs` (re-export) |
| **Тест** | `crates/strangecoin-core/src/address.rs::test_round_trip`, `::test_checksum_error`, `::test_hrp_validation`, `::test_network_id_hrp_mapping`; интеграционный bech32-transfer на `rsc1` — `tests/two_clients.rs::bech32_address_transfer`; миграция legacy-DB (base64→bech32) — `tests/address_migration.rs::legacy_base64_balances_migrate_to_bech32_on_open` |

---

## 5b. Additional Storage / Wire Vectors (S3-P14 + Stage 4 wire extension)

V-43..V-47 добавлены S3-P14 (storage layer). V-48..V-52 добавлены в
§5b инкрементально S4-res-P01/P02/P03 (wire snapshot/witness), чтобы не
менять уже зарегистрированные ID и не перезаписывать строки; новые
dev-experience-векторы Stage 4 (V-53..V-60) регистрируются в §5d.

#### V-43: Snapshot Forging

| Поле | Значение |
|------|----------|
| **ID** | V-43 |
| **Название** | Snapshot Forging (подделанный state-snapshot) |
| **STRIDE** | Tampering / Spoofing |
| **Описание** | Атакующий подменяет snapshot-файл (или подсовывает враждебный), чтобы узел-новичок принял ложное состояние/tip: неверный state root, чужая сеть, испорченный контент, перезапись существующей БД. До Stage 3 snapshot не существовал (Stage 2 residual §1). |
| **Stage 3 Mitigation (S3-P13, ADR-0026)** | **Mitigated (fail-closed).** `verify_file` (`crates/strangecoin-storage/src/snapshot.rs:290`): 4-step — blake3 checksum → `network_id` match → state-root recompute из accounts → tip hash + window linkage; `import` (`:362`) только после verify + `NotFreshDatabase` (не-fresh БД → reject, перезапись невозможна); canonical byte-identical export (детерминизм). Инвариант #25. |
| **Stage** | S3-P13 (Stage 3) |
| **Residual Risk** | Средний→низкий. Формат закрывает подделку контента; freshness относительно честной цепочки (старый валидный snapshot) и транспортная подмена файла — Stage 4+ (wire transport + versioning; `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` §1). |
| **Monitoring** | Reject-счётчики verify (checksum/network_id/state-root/tip mismatch); alert на систематические отказы verify. |
| **Код** | `crates/strangecoin-storage/src/snapshot.rs` (`export:181`, `verify_file:290`, `import:362`), `src/cli/snapshot.rs` |
| **Тест** | `tests/snapshot_sync.rs::forged_body_is_rejected`, `::corrupt_checksum_is_rejected`, `::wrong_network_id_is_rejected`, `::import_requires_fresh_db`; unit `snapshot.rs::forged_state_root_is_rejected`, `::bad_magic_is_rejected`, `::header_round_trip` |

#### V-44: Snapshot Withholding

| Поле | Значение |
|------|----------|
| **ID** | V-44 |
| **Название** | Snapshot Withholding (отказ в выдаче/дистрибуции snapshot) |
| **STRIDE** | Denial of Service |
| **Описание** | Атакующий/некомпетентный оператор удерживает или цензурирует snapshot-файлы (mirror'ы), вынуждая новые узлы идти полным replay — потеря скорости bootstrap; возможен избирательный выдача старых файлов (связано с freshness V-43). |
| **Stage 3 Mitigation (S3-P13, ADR-0026)** | **Частично (availability residual).** На уровне формата не решаемо: узел без честного файла детерминированно падает на полный replay (correctness сохраняется — invariant #1, скорость теряется); fallback-путь покрыт тестом catch-up. Operational mitigation — множественные независимые mirrors (Stage 4 ops guidance). |
| **Stage** | S3-P13 (Stage 3) |
| **Residual Risk** | Средний (availability, не integrity). Полное решение — wire snapshot transport (Stage 4+) с несколькими пиров-источниками. |
| **Monitoring** | Доля узлов, завершивших bootstrap через snapshot vs replay; mirror availability probes (Stage 4 ops). |
| **Код** | `crates/strangecoin-storage/src/snapshot.rs` (file-based path, P2P-transport отсутствует по дизайну — ADR-0026 §Transport residual) |
| **Тест** | `tests/snapshot_sync.rs::snapshot_node_catches_up_via_direct_blocks` (replay-fallback работает без snapshot) |

#### V-45: Witness Forgery / Wire Omission

| Поле | Значение |
|------|----------|
| **ID** | V-45 |
| **Название** | Witness Forgery / Wire Omission (подделка или отсутствие stateless-witness на wire) |
| **STRIDE** | Tampering / Spoofing |
| **Описание** | На relay-пути (будущий wire) блок сопровождается witness'ом: атакующий может подделать proof, опустить touched-address (omission), прислать truncated/malformed bytes, неизвестную версию формата — чтобы light-валидация приняла ложное состояние. Ядро-функция verify существовала с S1-P07 (V-36), wire-формат появился в Stage 3. |
| **Stage 3 Mitigation (S3-P11)** | **Mitigated (node-side + codec).** `verify_incoming_block_with_witness` (`src/blockchain/blockchain_facade.rs:605`) → `verify_block_stateless` (`crates/strangecoin-core/src/state/witness.rs:279`): parent state-root сверка + touched-address completeness + SMT-proof verify; wire codec (`deserialize_state_witness:116`) fail-closed: unknown `WITNESS_FORMAT_VERSION`, unsorted addresses, truncated/trailing bytes, absurd proof count → reject; golden vector пинит формат. Инвариант #19-adjacent; core-тесты V-36 остаются. |
| **Stage** | S1-P07 (core) + S3-P11 (wire codec + node path) |
| **Residual Risk** | Средний→низкий. Relay-путь закрыт S4-res-P02 (v1) и S4-res-P03 (v2, `verify_block_stateless_with_vm`); fuzz decoder v1/v2 — 15-я цель nightly (CI-only). Остаток: контрактные блоки от v1-пиров по-прежнему typed-reject (`ContractBlockUnsupported`) — требуется `Capability::WitnessV2`; мульти-пировый кворум witness — ops-residual. |
| **Monitoring** | Reject-счётчики witness verify (proof mismatch, missing address, decode fail); alert на всплеск от узла. |
| **Код** | `crates/strangecoin-core/src/state/witness.rs` (`serialize_state_witness:94`, `deserialize_state_witness:116`, `verify_block_stateless:279`), `src/blockchain/blockchain_facade.rs::build_witness_for_block:545` / `::verify_incoming_block_with_witness:605` |
| **Тест** | core `tests/witness.rs` (22: `tampered_balance_rejected`, `forged_state_root_rejected`, `missing_touched_address_rejected`, `witness_codec_rejects_unknown_version`, `witness_codec_rejects_unsorted_addresses`, `witness_codec_rejects_truncated_and_trailing_bytes`, `witness_codec_golden_vector`, proptests); `tests/stateless_light_client.rs` (3: `corrupted_witness_proof_byte_is_rejected`, `witness_missing_touched_address_is_rejected`) |

#### V-46: RocksDB Crash Divergence

| Поле | Значение |
|------|----------|
| **ID** | V-46 |
| **Название** | RocksDB Crash Divergence (расхождение после crash/неконсистентный disk-state) |
| **STRIDE** | Tampering / Denial of Service |
| **Описание** | Смена backend LevelDB→RocksDB меняет crash-recovery-семантику (WAL, compaction, CF): kill во время write → half-applied batch → disk-состояние расходится с цепочью; порча/несовместимость schema version при обновлении; osиротевший LOCK блокирует рестарт. Расхождение disk vs chain = форк/недоступность узла. |
| **Stage 3 Mitigation (S3-P06/S3-P08/S3-P10, ADR-0024)** | **Mitigated.** (1) Атомарный WriteBatch — все op'ы или ни gördüğü (тест100-op batch через reopen); WAL restore после child-abort; (2) schema-version guard fail-closed: fresh→init, mismatch→`StorageError::SchemaVersion`, bad-len→`Corrupt`, без auto-upgrade (`rocks.rs:110-129`, `SCHEMA_VERSION=1`); (3) kill-sweep детерминированный k∈{0,1,5,50} + stale-LOCK auto-release; (4) invariant #1 — rebuild from chain остаётся авторитетом при любом disk-состоянии; (5) миграция LevelDB fail-closed (parse-all → temp + atomic rename → `.leveldb.bak`). Инварианты #23/#24. |
| **Stage** | S3-P06/S3-P08/S3-P10 (Stage 3) |
| **Residual Risk** | Низкий. Compaction/файл-системные семантики верифицированы suite'ом на локальном host; multi-platform crash-поведение — CI/release (не верифицируемо локально, Windows host). C++ toolchain drift — pin `rocksdb = "=0.25.0"` (SCIP-only update). |
| **Monitoring** | Open-fail counter (SchemaVersion/Corrupt); crash-loop detection на рестартах; alert на repeated verify-guard rejects. |
| **Код** | `crates/strangecoin-storage/src/rocks.rs` (`open:84`, guard `:110-129`), `src/schema.rs::SCHEMA_VERSION:57`, `src/storage/migrations.rs` (fail-closed миграция) |
| **Тест** | `crates/strangecoin-storage/tests/crash_recovery.rs` (5: `crash_kill_after_{0,1,5,50}_reopens_atomically`, `stale_lock_is_auto_released_after_child_kill`); `tests/rocks_engine.rs::schema_version_guard_fails_closed_on_mismatch_and_corruption`, `::crash_smoke_wal_restores_after_child_process_abort`, `::write_batch_applies_all_100_ops_atomically_across_reopen`; `tests/leveldb_migration.rs::corrupt_legacy_fails_closed`, `::interrupted_migration_resumes_and_divergent_chains_refuse` |

#### V-47: Pruning Replay Weakness

| Поле | Значение |
|------|----------|
| **ID** | V-47 |
| **Название** | Pruning Replay Weakness (ослабление replay-verifiability через pruning) |
| **STRIDE** | Denial of Service / Tampering |
| **Описание** | Удаление исторических данных ослабляет способность узла проверять/пересылать глубокую историю: агрессивный sweep теряет нужные данные; если бы pruning трогал current state — stale/replay-состояние могло бы пройти проверку (EIP-4444 analog); ошибочный boundary = потеря consensus-состояния. |
| **Stage 3 Mitigation (S3-P12, ADR-0025)** | **Mitigated (boundary) + SCIP residual.** `sweep` (`pruning.rs:180`) удаляет только `state_history`-дельты старше height-window — current `state`/`blocks`/`meta` не прюнятся (инвариант #26); `[node] mode = archival` → полный no-op; expiry-маркеры — только в history-подпространстве, bounded 1/адрес; триггер height-based (детерминизм, без wall-clock); state expiry (удаление current state, реальный replay-ослабляющий фактор) — НЕ реализован, SCIP-gated (ADR-0025); deep re-org за пределами окна → полный rebuild-from-chain (correctness сохраняется). |
| **Stage** | S3-P12 (Stage 3) |
| **Residual Risk** | Низкий (при default retention 5000). Глубокая история за пределами окна недоступна для точечных запросов (blocks не прюнятся — только state-дельты); receipts — derived/не персистятся (prune-остаток — SCIP carry-over). |
| **Monitoring** | PruneReport-метрики (удалено записей, маркеры); alert если swept-контент > ожидаемого window; disk-usage тренд. |
| **Код** | `crates/strangecoin-storage/src/pruning.rs` (`should_sweep:163`, `sweep:180`), trigger в `src/blockchain/state_cache.rs::save_state_engine`, `src/config.rs` (`[pruning]`, `[node] mode`) |
| **Тест** | `tests/pruning.rs` (6: `sweep_deletes_history_below_window_and_spares_state_blocks_meta`, `archival_node_mode_never_prunes_history`, `expiry_marker_written_for_dormant_address_without_deleting_state`, `disk_usage_smoke_pruned_key_count_below_control`, `adopt_path_sweeps_state_history_on_height_boundaries`, `archival_disabled_zero_window_and_unreached_window_are_noops`); unit `pruning.rs` (7: `identical_inputs_produce_identical_reports_and_state`, `should_sweep_is_height_based_and_gated`, ...) |

---

#### V-48: Wire Snapshot Peer Eclipse / Substitution

| Поле | Значение |
|------|----------|
| **ID** | V-48 |
| **Название** | Eclipse-подмена snapshot-пира (S4-res-P01, ADR-0026 Amendment B) |
| **STRIDE** | Tampering / Information Disclosure |
| **Описание** | Атакующий контролирует единственного snapshot-capable пира и отдаёт валидный, но чужой/старый снимок: новый узел импортирует состояние из непроверенного источника, минуя честную цепочку. File-based путь (S3-P13) эту угрозу не покрывал — подмена транспортного слоя не детектировалась протоколом. |
| **Stage 4 Mitigation (S4-res-P01, ADR-0026 Amendment B)** | **Mitigated (commitment + freshness).** Обязательны capability `Snapshot=0x10` в HELLO и Noise-XX аутентификация (`node_id = blake3(pubkey)`); commitment-first заголовок проверяется до загрузки тела; полные 4 шага `verify_bytes` (checksum → network_id → SMT root → tip/linkage) и `import_bytes` с fresh-DB guard. Freshness считается по максимуму `hello.height` среди snapshot-capable пиров; при отсутствии честного height-источника узел отказывается от снимка и уходит в full-replay. Несколько независимых snapshot-пиров — около-протокольная мера (ADR-0026 withholding residual). |
| **Stage** | S4-res-P01 (Stage 4) |
| **Residual Risk** | Средний. Кворумная проверка между несколькими снимками не реализована; при едином compromised-источнике с корректным commitment и свежей высотой подмена детектируется только post-catch-up link проверкой (шаг d) и мониторингом. |
| **Monitoring** | warn-log при отказе снимка / falleback; счётчик `SnapshotViolation::{CorruptCommitment,StaleHeader}` в peer scoring; сравнение tip'ов после catch-up. |
| **Код** | `crates/strangecoin-net/src/snapshot/{mod,client}.rs`, `protocol/snapshot.rs::check_snapshot_header`, `crates/strangecoin-storage/src/snapshot.rs::verify_bytes/import_bytes`, `src/snapshot_wire.rs` |
| **Тест** | `tests/snapshot_wire.rs::{new_node_syncs_snapshot_over_wire_without_full_replay,forged_chunk_is_rejected_by_storage_commitment_verify,wrong_network_id_is_rejected_before_body_download,stale_snapshot_is_rejected,peer_without_snapshot_capability_is_gated_out}` |

#### V-49: Snapshot Chunk Flood (serving-side DoS)

| Поле | Значение |
|------|----------|
| **ID** | V-49 |
| **Название** | Chunk-flood / unbounded snapshot dump (S4-res-P01) |
| **STRIDE** | Denial of Service |
| **Описание** | Любой пир может требовать multy-GB снимок; без отдельного лимитера один GET_SNAPSHOT инициирует неограниченную серию chunk'ов и выбиваетerving-ноду по CPU/IO/bandwidth. |
| **Stage 4 Mitigation (S4-res-P01, ADR-0026 Amendment B)** | **Mitigated (bounded).** App-level chunk 32 KiB, общий лимит 256 MiB, ≤8192 chunk'ов; отдельные токен-бакеты `get_snapshot` (100/10s) и `snapshot_chunk` (2000/10s) плюс основной бакет ADR-0023; мусорные/дублированные/non-monotonic chunk'ы получают `SnapshotViolation::JunkChunk` (2 violation units) по ADR-0022. Сервинг доступен только при согласованном capability bit. |
| **Stage** | S4-res-P01 (Stage 4) |
| **Residual Risk** | Низкий. Полностью легальный 256-MiB снимок остаётся дорогим; лимиты tun-able через `rate_limit_per_type`, но не адаптируются под реальный размер state. |
| **Monitoring** | rate-limit ban events, `SnapshotViolation::JunkChunk` рост, метрика размера отдаваемого снимка. |
| **Код** | `crates/strangecoin-net/src/protocol/snapshot.rs` (caps), `rate_limiter.rs` (buckets), `peer/connection_loop.rs::serve_snapshot_request`, `peer/scoring.rs::SnapshotViolation` |
| **Тест** | `tests/snapshot_wire.rs::chunk_rate_limit_is_enforced`, unit `protocol/snapshot.rs::{chunk_round_trip_and_caps,malformed_header_is_rejected}`, `peer/scoring.rs::snapshot_violations_feed_scoring_units` |

#### V-50: Snapshot Freshness / Rollback via Height Gossip

| Поле | Значение |
|------|----------|
| **ID** | V-50 |
| **Название** | Старый валидный снимок как rollback-вектор (S4-res-P01) |
| **STRIDE** | Tampering / Replay |
| **Описание** | `verify_bytes` подтверждает целостность и принадлежность сети, но не свежесть: корректный снимок другой высоты принимался за актуальный (RESIDUAL_RISKS_STAGE4_PLUS §1 freshness/rollback). |
| **Stage 4 Mitigation (S4-res-P01, ADR-0026 Amendment B)** | **Mitigated (height-based).** Заголовок снимка проверяется до скачивания тела; `header.height + max_age_blocks >= reference_tip`, где reference tip = максимум `hello.height` среди snapshot-capable пиров. Отсутствие reference height = typed fail-closed + full-replay, never fabricated freshness. Порог настраивается `[sync] max_age_blocks`. |
| **Stage** | S4-res-P01 (Stage 4) |
| **Residual Risk** | Низкий. Один сокрытый/подменённый пир может завысить `hello.height` (sybil-повышение reference); защита — несколько независимых пиров и peer scoring (V-1/V-17). |
| **Monitoring** | stale-reject log с `(height, reference_tip)`; расхождение между снимком и tip'ом после catch-up. |
| **Код** | `crates/strangecoin-net/src/protocol/snapshot.rs::check_snapshot_header`, `peer/pool.rs::advertised_height`, `src/config.rs::[sync] max_age_blocks` |
| **Тест** | `tests/snapshot_wire.rs::stale_snapshot_is_rejected`, `withholding_degrades_to_full_replay`, unit `protocol/snapshot.rs::header_round_trip_and_commitment` |

#### V-51: Witness v2 Storage-Proof Forgery / Version Downgrade

| Поле | Значение |
|------|----------|
| **ID** | V-51 |
| **Название** | Подделка storage-sibling proof или downgrade witness v2→v1 (S4-res-P03) |
| **STRIDE** | Tampering / Spoofing |
| **Описание** | light-клиент теперь исполняет VM на witness-состоянии: атакующий может подделать 256-братский SMT-путь слота, опустить слот/код-преймаж или выдать v1-тело за v2 (либо навязать v1-пиру контрактный блок), чтобы скрыть изменение storage_root и принять ложный POST-root. |
| **Stage 4 Mitigation (S4-res-P03, ADR-0024 Amendment E)** | **Mitigated (fail-closed).** Каждый слот проверяется `verify_storage_proof` против `storage_root` из account proof, полнота набора — пересчётом `contract_storage_root`, код — `blake3(code) == code_hash` перед `register_code`; адресные proof'ы — `verify_proof` + проверка `key_hash`. v1/v2 различаются тегами `0x15/0x16` vs `0x17/0x18` и capability `Witness=0x20`/`WitnessV2=0x40`: v1-тело на v2-ответе и любая неизвестная версия отвергаются до аллокации. Расх capability = typed error **без** `WitnessViolation`; подделка proof'ов = `Forged`, битый decode = `Malformed`. |
| **Stage** | S4-res-P03 (Stage 4) |
| **Residual Risk** | Низкий. Доказательство покрывает все слоты затронутых контрактов (4 MiB wire cap), но вложенные вызовы адресов вне touched-множества остаются вне witness (FBP); persistent SMT и Verkle — SCIP-gated. |
| **Monitoring** | `WitnessViolation::{Malformed,Forged}` по пирам, reject-логи `witness v2 decode failed` / `stateless verification failed`, доля v2-negoтиаций. |
| **Код** | `crates/strangecoin-core/src/state/{witness.rs,sparse_merkle.rs}`, `crates/strangecoin-net/src/{protocol/witness.rs,witness/client.rs}`, `src/witness_wire.rs` |
| **Тест** | `crates/strangecoin-core/tests/witness.rs` (v2 golden/negative/tamper), `tests/stateless_light_client.rs::{contract_block_is_verified_statelessly_over_wire_v2,v1_only_peer_is_negotiated_out_of_witness_v2,forged_wire_witness_v2_is_rejected_and_scores_the_peer}`, `tests/stateless_vm_differential.rs` |

#### V-52: Verify-Path Gas / Witness-Size Exhaustion

| Поле | Значение |
|------|----------|
| **ID** | V-52 |
| **Название** | DoS черезgas-exhaustion или размер witness v2 на stateless-пути |
| **STRIDE** | Denial of Service |
| **Описание** | Злоумышленный пир может прислать контрактный блок с огромным `gas_limit`, бесконечным циклом в calls или witness с намеренно большим числом proof'ов/слотов/кода — светлый узел может потратить неограниченное время/память до отказа. |
| **Stage 4 Mitigation (S4-res-P03, ADR-0024 Amendment E)** | **Mitigated (bounded).** Verify-путь применяет тот же консенсусный лимит `BLOCK_GAS_LIMIT` к сумме `Create`/`Call` `gas_limit` **до** VM-кадра; каждая рамка получает только объявленный tx-бюджет; wasmi fuel/trap даёт typed `VmError::OutOfGas` (никогда panic/бесконечный цикл). Декодер проверяет счётчики против остатка буфера до аллокации, `MAX_CODE_SIZE` и 256-братских proof'ов; wire body капсится 4 MiB. Истощение = typed `CoreError::WitnessGasLimitExceeded`. |
| **Stage** | S4-res-P03 (Stage 4) |
| **Residual Risk** | Низкий. Полностью легальный блок у `BLOCK_GAS_LIMIT` остаётся дорогим для light-клиента (по прецеденту V-49); лимит консенсусный, tun-ing — только SCIP. |
| **Monitoring** | `WitnessGasLimitExceeded` в логах, длительность verify, размер принятых witness body. |
| **Код** | `crates/strangecoin-core/src/state/witness.rs::verify_block_stateless_with_vm`, `vm/gas.rs::BLOCK_GAS_LIMIT`, `protocol/witness.rs::MAX_WITNESS_WIRE_LEN` |
| **Тест** | `crates/strangecoin-core/tests/witness.rs::witness_v2_verify_path_is_gas_bounded`, `tests/stateless_vm_differential.rs::gas_exhaustion_is_bounded_and_verdicts_still_match`, `protocol/witness.rs::oversize_witness_is_rejected_before_allocation` |

---

## 5c. MCP-Specific Vectors (добавлено AI-P07)

**Namespace.** В `ARCHITECT.md` §19.6 и `docs/spec/mcp_server.md` используются
ID V-43 (MCP tool poisoning) и V-44 (ACP/MCP spam). В §5b этого документа
те же номера заняты Stage 3 snapshot-векторами (forging/withholding;
ADR-0029 amendment 12 фиксирует коллизию). Чтобы не перезаписывать
существующие строки, MCP-векторы регистрируются здесь как `V-MCP-01/02` —
это те же угрозы, что ARCHITECT V-43/V-44, но с однозначным namespace.

#### V-MCP-01: MCP Tool Poisoning / Unauthorized Write Tool

| Поле | Значение |
|------|----------|
| **ID** | V-MCP-01 (= ARCHITECT §19.6 V-43) |
| **Название** | MCP Tool Poisoning / вызов state-changing tool без авторизации |
| **STRIDE** | Spoofing / Elevation of Privilege / Tampering |
| **Описание** | Враждебный MCP-клиент или скомпрометированный LLM-агент вызывает `submit_tx` и мутирует mempool, минуя permission-матрицу AI-P06; подменяет tool-ответ (unsigned envelope) или выдаёт недетерминированный вывод за канонический. |
| **AI-P07 Mitigation** | **Mitigated (fail-closed).** Каждый JSON-RPC ответ и каждое событие подписаны Ed25519 node-ключом над canonical JSON (`signing::verify_envelope`); `SessionAuthorizer` seam (`crates/strangecoin-mcp/src/session.rs`) + root-адаптер `src/mcp_authorizer.rs` требуют AI-P06 height-based сессию с правом `SubmitTransaction` **на обоих транспортах**, включая stdio. Отсутствие токена/авторизатора/права → подписанный `-32002 Rejected`. Детерминизм вывода (#23) покрыт N=3 byte-equality + fuzz `mcp_determinism`. |
| **Stage** | AI-P07 (Stage 4), ADR-0029 amendment 13 |
| **Residual Risk** | Низкий. `call_contract` — read-only staticcall и остаётся анонимным (документировано); будущий state-changing режим обязан использовать тот же seam. Ключ подписи — node identity, ротация — ops-задача Stage 6. |
| **Monitoring** | Счётчики MCP request/error (`RequestMetrics`), reject-счётчики `-32002`, alert на всплеск от одного `client_key`. |
| **Код** | `crates/strangecoin-mcp/src/{lib,signing,session,tools/submit_tx}.rs`, `src/mcp_authorizer.rs`, `src/storage/agent_session.rs` |
| **Тест** | `tests/mcp_server.rs::{mcp_response_signature,mcp_write_tool_auth_fail_closed,mcp_determinism_3_nodes,mcp_pagination_determinism}`, `crates/strangecoin-mcp/tests/determinism.rs` |

#### V-MCP-02: MCP Resource Exhaustion / Slow Consumer

| Поле | Значение |
|------|----------|
| **ID** | V-MCP-02 (= ARCHITECT §19.6 V-44) |
| **Название** | MCP flood / неограниченные ресурсы / блокировка consensus медленным потребителем |
| **STRIDE** | Denial of Service |
| **Описание** | Клиент запрашивает блок с огромным `txs`, бесконечную историю событий или заваливает read-tools запросами; медленный SSE/stdio-потребитель держит lock и может заблокировать EventBus/consensus. |
| **AI-P07 Mitigation** | **Mitigated (bounded).** `[mcp] max_page` (default 64, validation 1..=4096), `max_resource_bytes` 1 MiB → подписанный `-32030 TooLarge`; height-keyed history ring buffer с ёмкостью; SSE channel 16, stdio writer `try_lock`, SSE `try_send` + signed `notifications/strangecoin/resubscribe` с `fromHeight`; event-кадры ≤64; консумация токенов pure bucket `try_consume_at` → `-32029 RateLimited`. |
| **Stage** | AI-P07 (Stage 4), ADR-0029 amendment 13 |
| **Residual Risk** | Низкий. stdio доверяет родительскому процессу на транспортном уровне, но теперь также лимитирован. Global per-IP лимит HTTP — ops/reverse-proxy задача (порт loopback по умолчанию). |
| **Monitoring** | `strangecoin_mcp_requests_total`/`errors_total`/latency (S4-core-P08), resub-hint счётчики, `max_page` reject-ы. |
| **Код** | `crates/strangecoin-mcp/src/{limits,history,stdio,http_sse}.rs`, `src/config.rs` (`[mcp] max_page`) |
| **Тест** | `tests/mcp_server.rs::{mcp_resource_size_caps,mcp_eventsubscription_frame_bounded}`, unit `limits.rs`/`history.rs` |

---

## 5d. Stage 4 Dev-Experience Vectors (добавлено S4-VER-P01)

#### V-53: JSON-RPC Public Port / Write-Surface Abuse

| Поле | Значение |
|------|----------|
| **ID** | V-53 |
| **Название** | Злоупотребление публичным JSON-RPC/write-surface (S4-core-P01/AI-P06) |
| **STRIDE** | Spoofing / Elevation of Privilege |
| **Описание** | Новый внешний listener `:8545`/`:9002` расширяет attack surface: атакующий пытается подписать транзакцию ключами узла, вызвать Stage 5 stub как реальный метод, выманить секреты через error-сообщения или подменить данные тестовым запросом. У Stage 0–3 такого HTTP-входа не было. |
| **Stage 4 Mitigation (S4-core-P01/AI-P06, `docs/spec/rpc_api.md`)** | **Mitigated (fail-closed).** `[rpc] enabled=false` default + loopback-only bind; узел не хранит wallet-ключи, `eth_sendTransaction` и keyless agent-подпись → typed `-32040 SigningNotSupported`; реализованные write-методы требуют канонические подписанные байты (`-32041/-32042`), stub'ы AA/sponsor → `-32601` со ссылкой на Stage 5; explorer REST write → 405; `Config::validate` отклоняет некорректные порты/лимиты/signer/TTL; `agent_signer="none"` по умолчанию. Инвариант #27. |
| **Stage** | S4-core-P01 / AI-P04 / AI-P06 (Stage 4) |
| **Residual Risk** | Низкий при loopback. Публичный порт — ответственность оператора (auth/TLS/reverse-proxy вне протокола); `agent_signer="node_seed"` — осознанный opt-in. Ops-metrics — S4-core-P08. |
| **Monitoring** | reject-счётчики `-32040/-32041/-32042/-32601`, число listener'ов, literal-blocklist fixture-чек (`agent_methods_contain_no_hardcoded_fixtures`, 7 известных литералов — не blanket source-gate: production `methods.rs` легитимно строит JSON через `serde_json::json!`), alert на всплеск write-запросов с одного IP. |
| **Код** | `src/config.rs::RpcConfig`/`default_rpc_agent_signer:163`, `crates/strangecoin-api/src/{server,methods,auth,error}.rs`, `src/mcp_authorizer.rs`, `src/blockchain/agent_backend.rs` |
| **Тест** | `tests/rpc_send_raw.rs` (4: `node_signing_is_honestly_unsupported`, `malformed_and_oversized_payloads_are_typed_errors`, `valid_signed_bytes_are_relayed_to_the_mempool`, `real_facade_validates_nonce_chain_id_and_replay`); `tests/agent_rpc.rs::{keyless_node_fails_closed_and_stubs_stay_typed,agent_methods_contain_no_hardcoded_fixtures}`; `crates/strangecoin-api/tests/explorer_rest.rs::write_methods_are_refused_and_cache_headers_are_honest` |

#### V-54: WebSocket / JSON-RPC Flood

| Поле | Значение |
|------|----------|
| **ID** | V-54 |
| **Название** | WS-subscription / batch-flood на JSON-RPC listener'е |
| **STRIDE** | Denial of Service |
| **Описание** | Атакующий открывает много WS-подписок, шлёт огромные батчи или держит медленного читателя, чтобы вытеснить легитимные запросы/события и исчерпать соединения/fd. HTTP и WS делят один listener — без ограничений один канал топит другой. |
| **Stage 4 Mitigation (S4-core-P01, `docs/spec/rpc_api.md` §6)** | **Mitigated (bounded).** Per-IP token bucket (`-32045`) с инжектируемым clock, `max_connections` semaphore общий для HTTP+WS (`-32046`), `max_batch_size=64` (`-32602`), `request_timeout_ms=5000`, детерминированные subscription id и явный unsubscribe; MCP-сторона дополнительно ограничивает EventBus-кадры ≤64 (V-MCP-02). |
| **Stage** | S4-core-P01 (Stage 4) |
| **Residual Risk** | Низкий. Легально дорогие подписки остаются; global per-IP лимит на reverse-proxy — ops; адаптивные лимиты — Stage 5+. |
| **Monitoring** | `-32045/-32046/-32602` счётчики, активные WS-сессии, event-rate на подписку, latency p99. |
| **Код** | `crates/strangecoin-api/src/{rate_limit,server,ws}.rs`, `docs/spec/rpc_api.md` §6 |
| **Тест** | `tests/rpc_rate_limit.rs` (3: `per_ip_token_bucket_rejects_burst_beyond_capacity`, `max_connections_is_enforced_fail_closed`, `malformed_payload_never_panics`), `tests/rpc_subscribe.rs` (2), `tests/rpc_eth_read.rs::batch_requests_preserve_order_and_are_bounded` |

#### V-55: MCP Write-Tool Session Abuse (Stage 4 namespace V-MCP-01/02)

| Поле | Значение |
|------|----------|
| **ID** | V-55 (= V-MCP-01/02 §5c; ARCHITECT §19.6 V-43/V-44) |
| **Название** | Захват write-инструмента MCP через долгоживущую сессию |
| **STRIDE** | Spoofing / Elevation of Privilege / Denial of Service |
| **Описание** | Скомпрометированный LLM-клиент держит stdio/HTTP+SSE сессию и пытается вызвать `submit_tx`, подменить signer/envelope, повторить старый кадр или бесконечно читать историю событий. Дополнительный слой поверх V-53 (JSON-RPC): авторизация live-сессии AI-P06. |
| **Stage 4 Mitigation (AI-P07, ADR-0029 amendment 13)** | **Mitigated (fail-closed + bounded).** Подпись Ed25519 каждого response/notification над canonical JSON (`Value`→`BTreeMap`), `verify_envelope` с `node_id = blake3(signer)`; `SessionAuthorizer` на `submit_tx` на ОБОИХ транспортах (root `src/mcp_authorizer.rs`), height-based TTL + `AgentSession` в meta CF; token bucket `-32029`, cursor pagination/resource caps `-32030`, height-keyed bounded history + resub-hint, EventBus-кадры ≤64. Неавторизованные write-вызовы → typed reject, never silent success. Инвариант #28. |
| **Stage** | AI-P02/AI-P06/AI-P07 (Stage 4) |
| **Residual Risk** | Низкий. Global per-IP HTTP-лимит — reverse-proxy; `call_contract` остаётся read-only анонимным; ротация node identity — ops Stage 6. См. §5c для исходной регистрации V-MCP-01/02. |
| **Monitoring** | `-32002/-32029/-32030` reject-ы, RequestMetrics, resub-hint счётчики, alert на один `client_key`. |
| **Код** | `crates/strangecoin-mcp/src/{signing,session,limits,history,stdio,http_sse}.rs`, `src/mcp_authorizer.rs`, `src/storage/agent_session.rs` |
| **Тест** | `tests/mcp_server.rs` (15: `mcp_write_tool_real_session_authorization`, `mcp_response_signature`, `mcp_pagination_determinism`, `mcp_resource_size_caps`, `mcp_eventsubscription_frame_bounded`, `mcp_determinism_3_nodes`, ...), `crates/strangecoin-mcp/tests/determinism.rs` (2), `fuzz/fuzz_targets/mcp_determinism.rs` (11 arms, CI-only) |

#### V-56: ACP Relay Spoofing / Replay (#24/#25 на relay-пути)

| Поле | Значение |
|------|----------|
| **ID** | V-56 (= V-ACP-01 surface,ARCHITECT V-44/V-45; **не** Stage-3 V-44/V-45) |
| **Название** | Подмена/повтор ACP-сообщения через agent relay (:9002/:8545) |
| **STRIDE** | Spoofing / Tampering / Replay |
| **Описание** | Агент отправляет сообщение через live `agent_*` или JSON-RPC relay, минуя direct `AcpHandler`: возможны replay nonce, подмена escrow txid, oversize payload, отсутствующая сессия. Без единого pipeline relay мог бы принять то, что direct-путь отвергает (#25/#24). |
| **Stage 4 Mitigation (AI-P03/P08/P09, ADR-0030 + Amendment A)** | **Mitigated (unified pipeline).** Envelope auth (secp256k1 over `canonical_json({message,sender_agent_id})`), write-ahead nonce (#25) до escrow-верификации (#24) и signature checks; `RealEscrowVault` требует tip-расписку `TxStatus::Success`; `acp/lifecycle/` + `bytx/` одним atomic batch в meta CF; height-only `sweep_timeouts_at`; relay (:9002) и `:8545` используют тот же `AcpHandler`, что и direct — `tests/agent_acp_relay.rs` доказывает идентичный on-chain settlement; replay/tamper/oversize/missing-session → typed `-32050`. Инвариант #29. |
| **Stage** | AI-P03 / AI-P08 / AI-P09 (Stage 4) |
| **Residual Risk** | Низкий. ACP-over-gossip relay и ZK-ACP — Stage 5+/6; lifecycle-проекции в indexer не ревертируются на reorg (derived UI, ADR-0024 Amendment C) — зафиксировано в `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` §2. |
| **Monitoring** | `AcpReject::{Replay,Escrow,Lifecycle,ProtocolViolation}` счётчики, relay reject `-32050`, lifecycle timeout sweep, escrow refund events. |
| **Код** | `crates/strangecoin-net/src/acp/{handler,nonce}.rs`, `crates/strangecoin-core/src/escrow.rs`, `src/acp/{settlement,lifecycle_notifier}.rs`, `src/storage/acp_lifecycle.rs`, `crates/strangecoin-api/src/acp_relay.rs` |
| **Тест** | `tests/agent_acp_relay.rs::{direct_and_relay_paths_yield_identical_on_chain_settlement,relay_rejects_replay_tamper_oversize_and_missing_session}`, `tests/acp_messages.rs` (8 incl. `acp_replay_rejected`, `acp_escrow_fraud_rejected`), `tests/acp_settlement.rs` (3 incl. `timeout_is_height_based_and_auto_refunds_once`), `tests/agents_three_party.rs` (2) |

#### V-57: Faucet Draining

| Поле | Значение |
|------|----------|
| **ID** | V-57 |
| **Название** | Истощение faucet hot-wallet через множественные IP/адреса |
| **STRIDE** | Denial of Service / Elevation of Privilege |
| **Описание** | Публичный faucet на testnet/regtest — новая поверхность: атакующий крутит адреса/IP, обходит дневные квоты, выжимает hot-wallet и блокирует легитимные запросы разработчиков. |
| **Stage 4 Mitigation (S4-core-P06, `docs/spec/faucet.md` §5)** | **Mitigated (bounded + fail-closed).** mainnet → typed fail-closed; отдельный HD hot-wallet, изолированный от node keystore; UTC-день 1 req/IP + 1 req/address в персистентном RocksDB (`try_consume_at` с инжектируемым временем); server-side captcha с честным dev-флагом; balance-floor alert; loopback-only listener; wall clock — только ops-обёртка `system_clock()` (не consensus path). |
| **Stage** | S4-core-P06 (Stage 4) |
| **Residual Risk** | Низкий/средний (availability). Распределённый атакующий со множеством адресов/IP требует внешнего WAF/нескольких инстансов — ops; hot-wallet key rotation — mainnet ops. |
| **Monitoring** | quota-reject счётчики per-IP/per-address, ёмкость hot-wallet balance, captcha failure rate, `/status` health. |
| **Код** | `src/faucet/{mod,rate_limit,config,agent}.rs`, `docs/spec/faucet.md` §5 |
| **Тест** | `tests/faucet.rs::{faucet_funds_devnet_and_enforces_daily_limit,faucet_fund_agent_emits_jsonl_for_ai_p05}`, unit `src/faucet/rate_limit.rs` (4: `utc_day_and_retry_are_deterministic`, `second_request_per_ip_is_rejected_and_persists_across_reopen`, `per_address_limit_is_independent_of_ip`, `utc_day_rollover_resets_the_quota`) |

#### V-58: Indexer Reorg Distortion

| Поле | Значение |
|------|----------|
| **ID** | V-58 |
| **Название** | Искажение derived-данных indexer/GraphQL при реорге |
| **STRIDE** | Tampering / Information Disclosure |
| **Описание** | Новый GraphQL/REST-слой отдаёт данные удалённой ветки, если reorg не совпадает с событийным потоком; курсор/пагинация могут «застрять» на старом tip; несовместимая версия формата читается молча. |
| **Stage 4 Mitigation (S4-core-P07, ADR-0024 Amendment B)** | **Mitigated (derived consistency).** EventBus-driven ingest с идемпотентным bootstrap/reindex; `index_block` вызывает `delete_height_ops` до записи; `reorg` спускается до common ancestor, Phase A delete в обратном порядке → Phase B put, один atomic batch, новый курсор `encode_cursor(new_height, new_tip)`; BE-ключи, lexicographic order == numeric; `INDEXER_FORMAT_VERSION=2` fail-closed с regenerate-hint. Инвариант #30. |
| **Stage** | S4-core-P07 / AI-P06 (Stage 4) |
| **Residual Risk** | Низкий для block/tx/activity. ACP-lifecycle проекции keyed by task и не ревертируются на reorg (derived UI, FBP); v1 indexer-БД не мигрируется (regenerate). См. `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` §2. |
| **Monitoring** | indexer tip lag vs node tip, reorg-events, cursor mismatch alert, format-version reject. |
| **Код** | `crates/strangecoin-indexer/src/{service,store,schema,graphql}.rs`, `src/indexer_bridge.rs` |
| **Тест** | `tests/indexer.rs` (3: `event_bus_indexing_is_idempotent_and_graphql_is_deterministic`, `reorg_rolls_back_superseded_tail_then_reindexes`, `two_agent_acp_activity_and_batch_are_real_index_rows`), `crates/strangecoin-indexer/src/graphql.rs::format_version_one_is_rejected_with_regenerate_hint`, unit `schema.rs` (3) |

#### V-59: Web UI XSS / CORS

| Поле | Значение |
|------|----------|
| **ID** | V-59 |
| **Название** | XSS/CORS в explorer / agent console / faucet SPA |
| **STRIDE** | Tampering / Information Disclosure |
| **Описание** | Chain-данные и ACP payload (произвольные строки/логи) попадают в DOM; злоумышленный URL или скрипт пытается читать API с другого origin; неверная конфигурация CORS открывает listener'ы наружу. |
| **Stage 4 Mitigation (S4-ui-P01..P04, ADR-0036)** | **Mitigated (bounded).** SolidJS escaping по умолчанию (никаких raw `innerHTML` с chain-данными); API base URL — из runtime config sidecar, не из пользовательского ввода; `[explorer] allowed_origins` + loopback-only listener; `npm run axe` gate (0 critical) и `gen_tokens.py --check` для контраста; общий `tools/web-kit/` и i18n-каталог исключают расхождение рендеров. FBP: axe в jsdom отключает `color-contrast` (нет layout), клавиатурные sequence — ручной PR checklist. |
| **Stage** | S4-ui-P01..P04 (Stage 4) |
| **Residual Risk** | Низкий. Браузерный axe/E2E в реальном layout — Stage 5+; ошибки CORS — ops-конфигурация. |
| **Monitoring** | CSP/CORS reject-логи, axe-critical счётчик в CI, i18n parity gate. |
| **Код** | `tools/{explorer/web,agent-console,faucet/web}/`, `tools/web-kit/`, `assets/design/tokens.toml`, `src/config.rs::[explorer] allowed_origins` |
| **Тест** | CI jobs `web-ui`/`agent-console-web`/`faucet-web` (vitest 21/27/16, axe 0 critical); `crates/strangecoin-ui/tests/token_contrast.rs`, `tests/{faucet_explorer_e2e,agent_console_e2e,docs_quickstart_smoke}.rs`; CI-run локально неверифицируем (нет `gh`) |

#### V-60: npm / Web Supply-Chain

| Поле | Значение |
|------|----------|
| **ID** | V-60 |
| **Название** | Компрометация npm-зависимостей web SPA / Pages deploy |
| **STRIDE** | Tampering / Elevation of Privilege |
| **Описание** | Три SPA на SolidJS+Vite впервые вводят Node.js toolchain и transitive npm-зависимости в поставку; подмена версии или компрометация билда может изменить UI/логику отображения балансов/ACP. |
| **Stage 4 Mitigation (S4-ui-P01..P03, ADR-0036)** | **Mitigated (pins + CI gates).** Node `22.23.5`/npm `10.9.9`, exact pins (`solid-js =1.9.20`, `@solidjs/router =0.15.4`, `vite =8.4.1`, `vitest =5.1.2`, `typescript =5.9.2`, `axe-core =4.9.1`, `@noble/* =2.4.0`) + закоммиченные `package-lock.json` в каждом SPA; `npm ci` + `npm audit --audit-level=high` в CI; один Pages-артефакт (`pages.yml`) с deploy gate. |
| **Stage** | S4-ui-P01..P03 (Stage 4) |
| **Residual Risk** | Низкий. CI-результаты (audit/axe/deploy) неверифицируемы с хоста без `gh`; Dependabot и повторные аудиты — Stage 5+. |
| **Monitoring** | npm audit findings, lockfile drift guard, Pages deploy status, SCA alerts. |
| **Код** | `tools/*/package-lock.json`, `.github/workflows/{ci.yml,pages.yml}`, `docs/ADR/0036-web-ui-stack.md` |
| **Тест** | CI jobs `web-ui`/`agent-console-web`/`faucet-web`: `npm ci`, `npm test`, `npm run i18n:check`, `npm run axe`, `npm audit --audit-level=high`; CI-only |

### 5e. Stage 5 economy/threshold vectors (S5-core-P01..P07, S5-VER-P01)

#### V-61: Threshold Key Holder Abuse / Premature Decryption

| Поле | Значение |
|------|----------|
| **ID** | V-61 |
| **Название** | Злоупотребление доверенным key holder / преждевременная расшифровка sealed-мемпула |
| **STRIDE** | Information Disclosure / Elevation of Privilege |
| **Описание** | v1 encrypted mempool использует одного доверенного key holder (subkey из node keystore): компрометация ключа/seed или сговор с майнером позволяют расшифровать payload до inclusion+N и вернуть frontrunning (V-8) / sandwich (V-10). Также: forged/malformed sealed-конверт, replay по ciphertext-txid, преждевременный reveal (< H+N), повторный reveal, oversize payload, подмена открытого fee bid. |
| **Stage 5 Mitigation (S5-core-P04, ADR-0040)** | **Mitigated (v1, bounded).** Envelope AEAD ChaCha20-Poly1305 (ключ `blake3(NodeKeypair::agent_subkey_seed() || "encrypted_mempool_v1")`, не из config; tampered tag/AAD → reject); `txid = blake3(ciphertext || salt)` (инвариант #12/#34, dedup/replay pre-decrypt); fee floor SCIP-0003 до расшифровки; signature/nonce/balance — только после расшифровки; height-based reveal boundary (`SEALED_REVEAL_DELAY = 2`) + node-level carrier existence/uniqueness проверка; isolated `Decryptor` seam (mining path не видит plaintext до H+N, тест через mock); nonce-commitment + fee-bid binding; `MAX_SEALED_PAYLOAD = 128 KiB - 256 B`; malformed/oversize → fail-closed + peer score; invalid-decrypt → `SealedInvalid` receipt (не success, майнер не получает fee); mode opt-in default off, **mainnet fail-closed** (testnet/regtest opt-in при SCIP-5 registry gate — уточнение ADR-0040 финализации `a2cc628`). **Residual (honest):** DKG/threshold key ceremony — Stage 6+; v1 доверяет key holder (ранняя расшифровка/сговор возможны при компрометации ключа); PoW без slashing — только потеря fee; stateless witness пути не покрывают sealed/reveal. |
| **Stage** | S5-core-P04 (Stage 5) |
| **Residual Risk** | Средний (v1 trusted holder) → Stage 6+ DKG. Компрометация node seed = компрометация key holder; mainnet до DKG — только opt-in. |
| **Monitoring** | Reveal-invalid rate, `SealedPending` age > N (stuck carrier), malformed envelope rejects, peer scoring события, encrypted_mode аудит конфигурации. |
| **Код** | `docs/ADR/0040-threshold-encryption-mempool.md`, `docs/SCIP/scip-0005-threshold-mempool.md`, `crates/strangecoin-core/src/mempool/encrypted.rs`, `src/mempool/encrypted.rs`, `crates/strangecoin-net/src/protocol/encrypted.rs` |
| **Тест** | `crates/strangecoin-core/tests/encrypted_envelope.rs`, `tests/encrypted_mempool.rs` (isolation/invalid-decrypt/replay/malformed), `fuzz/encrypted_envelope_decode` (CI-only) |

#### V-62: Bundler Censorship / Centralization

| Поле | Значение |
|------|----------|
| **ID** | V-62 |
| **Название** | Цензура / централизация opt-in bundler (S5-core-P05, ADR-0041) |
| **STRIDE** | Tampering / Denial of Service / Elevation of Privilege |
| **Описание** | Opt-in bundler (`[aa] bundler_enabled`) решает, какие UserOps попадают в блок; единственный bundler может цензурировать или переупорядочивать спонсируемые операции. |
| **Stage 5 Mitigation (S5-core-P05, ADR-0041)** | **Mitigated (v1, bounded).** Bundler default off (config.toml + restart); детерминированный отбор по effective tip → `user_op_hash`; `MAX_PENDING_USEROPS` + `BUNDLE_MAX_OPS`; `VALIDATE_USER_OP_GAS_LIMIT`; без фабрикации gas/fees; честные tip-only receipts; `plan_bundle` — чистая функция от пула; UserOp изолирован (#32), EntryPoint `0x08` — единственный путь исполнения. |
| **Stage** | S5-core-P05 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+: несколько конкурирующих bundler'ов, inclusion lists (Stage 7+), crates, глобальная репутация и slashing. |
| **Monitoring** | Bundle size / drop rate, UserOp pool age, reject-by-validation, отбор по tip |
| **Код** | `src/bundler/mod.rs`, `src/mempool/userop.rs`, `crates/strangecoin-core/src/aa.rs`, `crates/strangecoin-vm-wasm/src/precompiles/entry_point.rs` |
| **Тест** | `tests/account_abstraction.rs::{userop_pool_is_isolated_from_the_transaction_pool,validation_gas_is_bounded_and_bundle_reaches_a_block_receipt}` |

#### V-63: Base Fee Manipulation via Gas Spam

| Поле | Значение |
|------|----------|
| **ID** | V-63 |
| **Название** | Манипуляция `base_fee_per_gas` через gas-spam / fee-spiral (S5-core-P03, ADR-0039) |
| **STRIDE** | Tampering / Denial of Service |
| **Описание** | Заполнение блоков выше 50% gas target для резкого роста `base_fee` (+1/8 за блок) и вытеснения легитимных tx; подделка `base_fee_per_gas` в заголовке или fee-полях tx для несуществующего возврата; скачки fee разрушают предсказуемость прогнозов. |
| **Stage 5 Mitigation (S5-core-P03, ADR-0039)** | **Mitigated (fail-closed, bounded).** `next_base_fee` — ограниченный ±1/8 шаг вокруг 50% target с `base_fee_floor`; `validate_block_fees` отвергает поддельный `base_fee_per_gas` и битые fee-поля; `validate_tx_fee_fields` требует `priority <= cap` и `cap >= base`; burn — списание без кредита (supply падает), tip — отдельный coinbase-кредит (#20/#31); `TRANSFER_GAS_COST=21_000` + `BLOCK_GAS_LIMIT`; fee-прогнозы — pure functions (`nearest_rank_percentile`, `FEE_HISTORY_BLOCKS=16`). |
| **Stage** | S5-core-P03 (Stage 5) |
| **Residual Risk** | Низкий/средний (экономический): кратковременный fee-spiral при устойчивом spam; настройка target/elasticity — ops/SCIP; multidimensional fees (EIP-7706) — Stage 6+ research. |
| **Monitoring** | `base_fee_per_gas` vs floor, gas utilization ratio, reject count `validate_block_fees`, RBF rate |
| **Код** | `crates/strangecoin-core/src/economics/fee_market.rs`, `crates/strangecoin-core/src/state/inner.rs`, `src/blockchain/block_executor.rs`, `src/api/mod.rs`, `crates/strangecoin-mcp/src/tools/estimate_fee.rs` |
| **Тест** | `tests/eip1559.rs` (tamper→reject, bounded ±1/8, property 1000 блоков, byte-identical fee history), `tests/ui_fee_market.rs`, `tests/mcp_server.rs::mcp_economy_parity_with_eth_and_agent_fee_quote` |

#### V-64: Paymaster Quota / Sponsor Abuse (extension of V-48)

| Поле | Значение |
|------|----------|
| **ID** | V-64 (= расширение V-48 на agent sponsor-путь) |
| **Название** | Истощение депозита paymaster / обход квоты `agent_sponsorTx` (S5-core-P06, ADR-0032) |
| **STRIDE** | Denial of Service / Elevation of Privilege |
| **Описание** | Агент или скомпрометированная сессия затапливает `agent_sponsorTx`, чтобы слить депозит paymaster или обойти per-agent квоту; фабрикованная строка `sponsor_tx` скрывает злоупотребление; неверный `postOp` расчёт позволяет недоплатить gas. |
| **Stage 5 Mitigation (S5-core-P06, ADR-0032)** | **Mitigated (fail-closed, bounded).** Per-session token bucket + per-agent quota (BE-счётчики в meta CF, окно по высоте) + paymaster solvency floor до admission; typed `-32020 QuotaExceeded`, `-32021 PaymasterInsolvent`, `-32022 PolicyDenied`; реальная индексированная строка `sponsor_tx` (не фабрикация); `postOp` — целочисленный gas-actual settlement в том же блоке; `sponsor_quote` — read-only, квоту не расходует; решения — чистые функции от session/height/pool state, без wall clock/RNG. |
| **Stage** | S5-core-P06 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+/7: sponsor-signature verification и quota на admission-слое узла (не полностью on-chain); cross-agent quota sharing / глобальная репутация paymaster и slashing требуют PoS. |
| **Monitoring** | Quota reject rate, paymaster deposit floor, `postOp` over/under-estimate, `sponsor_tx` row count |
| **Код** | `crates/strangecoin-api/src/{methods.rs,paymaster.rs}`, `src/blockchain/node_paymaster.rs`, `src/storage/paymaster_quota.rs`, `src/faucet/paymaster.rs`, `docs/ADR/0032-stage5-paymaster-design.md` |
| **Тест** | `tests/paymaster.rs` (4), `tests/paymaster_quota.rs` (5), `tests/faucet_paymaster.rs` (4), `tests/account_abstraction.rs::paymaster_solvency_is_checked_before_inclusion`, `tests/mcp_server.rs::mcp_paymaster_quote_is_read_only_and_honest` |

#### V-65: Poisoned Relay / Relay-Subnet Eclipse

| Поле | Значение |
|------|----------|
| **ID** | V-65 |
| **Название** | Отравленный third-peer ACP relay / relay-subnet eclipse (S5-acp-P01, ADR-0034) |
| **STRIDE** | Spoofing / Tampering / Denial of Service / Information Disclosure |
| **Описание** | Агент за NAT зависит от сторонних relay-пиров: злонамеренный relay (или eclipse всех relay-capable пиров) может подделать источник, воспроизвести конверт, создать циклы/hop-усиление, флудить relay-путь или молча удерживать доставку. |
| **Stage 5 Mitigation (S5-acp-P01, ADR-0034)** | **Mitigated (v1, bounded).** Inner `AcpEnvelope` проверяется source secp256k1 подписью на каждом hop и не переподписывается; relay только `validate_relay_frame` (без nonce/escrow/settlement); outer frame — прозрачный `relay_path[]` + `hop_limit`, детекция дублей `NodeId`, bounded dedup и hard cap до аллокации; origin `NodeId` из Noise-сессии score-ится (ADR-0022); отдельный `acp_relay` rate bucket; forwarding opt-in (`[acp] relay_enabled` → `Capability::AcpRelay = 0x100`, default off), приём финального хопа — `Capability::AcpRelayRecipient = 0x200` (default on, BF-S5-012 / ADR-0034 Amendment A; без права форвардинга, с тем же source-sig/dedup/bucket/scoring); replay отвергается path-independent nonce (#25/#29). |
| **Stage** | S5-acp-P01 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+: best-effort доставка без ack, relay-большинство способно удерживать сообщения (eclipse); multi-path diversity, relay reputation, target route — Stage 6+. Inner подпись не связывает path/hop. |
| **Monitoring** | `AcpRelayViolation` scoring, relay-path depth, dedup hit rate, `acp_relay` bucket pressure, timeout rate |
| **Код** | `docs/ADR/0034-relayed-acp.md`, `crates/strangecoin-net/src/protocol/acp_relay.rs`, `crates/strangecoin-net/src/rate_limiter.rs` |
| **Тест** | `tests/acp_relay.rs` (parity + forged/replay/loop/hop/bucket), `cargo test -p strangecoin-net --features acp` |

#### V-66: SCIP Signaling Spam / Fake Activation Pressure

| Поле | Значение |
|------|----------|
| **ID** | V-66 |
| **Название** | Флуд signal-битами / попытка досрочной или откатной активации SCIP (S5-core-P01, ADR-0037) |
| **STRIDE** | Tampering / Elevation of Privilege / Denial of Service |
| **Описание** | Майнер/пул выставляет произвольные биты в `BlockHeader.scip_signals`, симулируя ≥75% поддержку несуществующего SCIP, блокируя другой SCIP, откатывая закрытое окно через reorg или подменяя activation registry на диске; `force_scip_activation` может быть ошибочно применён на mainnet/testnet. |
| **Stage 5 Mitigation (S5-core-P01, ADR-0037)** | **Mitigated (fail-closed, monotone).** `scip_signals` hash-committed в header (FORMAT_VERSION 8); `ActivationRegistry::{register,freeze_window}` fail-closed (`NonMonotonicActivation`/`DuplicateActivation`/`ClosedWindowConflict`), `revoke` → `RevocationForbidden`; порог ≥75% **cumulative work**; `activation_height = (window+1)*2016 + delay`; `STAGE5_SCIP_VERSIONS` проверяет порядок версий; `src/storage/scip_registry.rs` — детерминированный BE-кодек, corrupt → fail-closed; `force_scip_activation` — regtest/devnet-only, persist across restart. |
| **Stage** | S5-core-P01 (Stage 5) |
| **Residual Risk** | Низкий: при ≥75% cumulative work доминирующий пул легитимно задаёт повестку активации (по дизайну ARCHITECT §8); ops-контроль `force_scip_activation` на production; `docs/SCIP/scip-0003..0007` front matter остаётся Draft/TBD до mainnet freeze. |
| **Monitoring** | `scip_getScipStatus`, signal density по окну, закрытые окна, refusal-счётчики registry, аудит `force_scip_activation` |
| **Код** | `crates/strangecoin-core/src/governance/scip.rs`, `src/governance/mod.rs`, `src/storage/scip_registry.rs`, `src/blockchain/consensus_manager.rs`, `src/cli/scip.rs`, `docs/ADR/0037-scip-signaling-and-activation-registry.md` |
| **Тест** | `tests/scip_signaling.rs` (7), `tests/tail_emission.rs`, `tests/staking.rs::validator_deposit_is_gated_and_committed_to_the_state_root` |

---

## 6. Mitigations Map

### 6.1 Prompt → Vector Mapping (Stage 0)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **P01** | V-16 (DNS poisoning — seeds configuration) |
| **P04** | V-23 (key compromise — keystore encryption), V-27 (keystore theft) |
| **P05** | V-11 (cross-chain replay — chain_id), V-12 (intra-chain replay — nonce), V-26 (testnet isolation), V-30 (nonce manipulation) |
| **P06** | V-22 (compromised build — canonical serialization), V-03 (selfish mining — block hash) |
| **P07** | V-12 (replay — txid commitment), V-05 (51% — signature verification) |
| **P08** | V-04 (time-warp — difficulty retargeting), V-05 (51% — difficulty validation) |
| **P09** | V-04 (time-warp — MTP + future timestamp) |
| **P10** | V-29 (genesis manipulation — EXPECTED_GENESIS_HASH) |
| **P11** | V-05 (51% — emission validation, partial) |
| **P12** | V-13 (OOM — size limits), V-15 (invalid blocks — size validation) |
| **P13** | V-01 (eclipse — rate limiting), V-14 (spam txs — rate limit), V-15 (invalid blocks — ban), V-17 (sybil — connection limits) |
| **P14** | V-14 (spam txs — mempool cap), V-30 (nonce — mempool validation) |
| **P15** | V-28 (config leakage — secrets separation) |
| **P22 → D02** | All vectors (documentation, monitoring) |
| **P24 → D03** | V-22 (compromised build — reproducible builds, cosign, SLSA); V-33 (workflow fix) |

### 6.2 Prompt → Vector Mapping (Stage 1, добавлено S1-P21)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S1-P01** | V-32 (grant blocks → regtest-only flag; закрыт) |
| **S1-P05** | V-38 (consensus_version + activation height), V-39 (константы chain_id/network_id) |
| **S1-P06** | V-35 (state_root — инвариант #19) |
| **S1-P07** | V-36 (witness spoofing — tamper tests) |
| **S1-P08** | V-37 (tx_root — merkle enforce) |
| **S1-P14** | V-39 (network_id в genesis + HELLO) |
| **S1-P15** | V-42 (bech32 HRP) |
| **S1-P16** | V-34 (headers-first poisoning) |
| **S1-P17** | V-40 (RBF fee-war DoS) |
| **S1-P18** | V-41 (SyncEngine inbox flooding) |
| **S1-P19** | Fuzz/soak canonical decoders (V-13 adjacent; Monitoring §8.4) |
| **S1-P20** | Ре-аудит 22 инвариантов (all vectors — no regressions) |
| **S1-P21** | V-34..V-42 (документирование этого раздела) |

### 6.2b Prompt → Vector Mapping (Stage 1.5, добавлено S1.5-P18)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S1.5-P06** | V-21 (wasmi sandbox, crate + WasmiExecutor) |
| **S1.5-P09** | V-21 (gas metering — infinite loops), V-20 (block gas limit как глобальный ceiling) |
| **S1.5-P10** | V-21 (host functions whitelist — 13 функций) |
| **S1.5-P11** | V-19 (modexp precompile + checked dispatcher lengths) |
| **S1.5-P13** | V-18 (reentrancy guard: non_reentrant + call_stack), V-19 (MAX_CODE_SIZE в verify_transaction), V-20 (MAX_STORAGE_PER_CONTRACT), V-21 (MAX_MEMORY_PAGES / MAX_STACK_HEIGHT / MAX_CALL_DEPTH) |
| **S1.5-P14** | Инвариант #18 (Receipt на каждый tx — audit trail для VM-атак) |
| **S1.5-P15** | Инвариант #15 (enforce_receipt_gas_limit post-execution), инвариант #19 extension (contract storage в state root), V-20 (flush только в пределах cap) |
| **S1.5-P16** | V-21 (differential wasmi vs wasmtime), V-19/V-20 adjacent (fuzz gas_metering / storage_trie / host_functions) |
| **S1.5-P17** | V-18 (e2e reentrancy attack rejected), V-20/V-21 (e2e gas exhaustion) |
| **S1.5-P18** | V-18..V-21 (документирование митигаций этого раздела; regression 22 инвариантов) |

### 6.2c Prompt → Vector Mapping (Stage 2, добавлено S2-P23)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S2-P07** | V-24 (Noise XX handshake state machine, forward secrecy) |
| **S2-P08** | V-24 (ChaCha20-Poly1305 transport, anti-replay nonces), V-13 adjacent (framing size check до аллокации — инвариант #16 ext) |
| **S2-P09** | V-24 (Ed25519 node_id auth — MITM detection), V-17 adjacent (Sybil требует per-node keypair) |
| **S2-P10** | V-39 regression (HELLO network_id, MIN_PROTO_VERSION=2), V-01 adjacent (capabilities gating) |
| **S2-P11** | V-01 (multi-source bootstrap), V-16 (DNSSEC validation + hard-coded IPs + ADDR gossip) |
| **S2-P12** | V-17 (per-IP-range connection cap), V-01 (peer store/manager + ban state machine) |
| **S2-P13** | V-14 adjacent (INV dedup ограничивает gossip-flood), V-41 adjacent (per-peer dedup) |
| **S2-P14** | V-13 adjacent (compact-block size caps), инвариант #7 regression |
| **S2-P15** | Erlay reconciliation (bandwidth scaling; fallback full relay — no tx loss) |
| **S2-P16** | V-14 (token bucket + per-message caps + ban threshold, ADR-0023) |
| **S2-P17** | V-15 (invalid_blocks factor + ban ladder), V-17 (scoring + bans), V-01 (scoring), ADR-0022 |
| **S2-P18** | V-13 adjacent (deprecated plaintext-сообщения удалены — меньше attack surface) |
| **S2-P19** | V-24 (единый Noise-транспорт, plaintext-путь удалён), V-02 (sync через encrypted сессии) |
| **S2-P21** | Fuzz 4 network targets: noise_handshake / gossip_inv / compact_blocks_fill_up / erlay_reconciliation (V-24/V-13/V-14 adjacent, CI-side) |
| **S2-P22** | Интеграционные тесты: V-01/V-14/V-15/V-17/V-24 (`tests/net_*.rs`) |
| **S2-P23** | V-1/V-2/V-14/V-15/V-16/V-17/V-24 (документирование митигаций этого раздела; regression 22 инвариантов — `docs/stage2/INVARIANTS_ENFORCED.md`) |

### 6.2d Prompt → Vector Mapping (Stage 3, добавлено S3-P14)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S3-P06** | V-46 (RocksDbEngine: атомарный WriteBatch, schema guard, crash smoke) |
| **S3-P07** | V-46 adjacent (per-block записи + `state_history` pre-apply — меньше write-amplification, invariant #1 regression) |
| **S3-P08** | V-46 (LevelDB→RocksDB миграция fail-closed: parse-all, atomic rename, `.leveldb.bak`, divergent refusal) |
| **S3-P10** | V-46 (crash-recovery kill-sweep k∈{0,1,5,50} + stale-LOCK), V-47 adjacent (perf-suite не трогает boundary) |
| **S3-P11** | V-45 (witness wire codec fail-closed + node verify path + light-client e2e) |
| **S3-P12** | V-47 (height-window boundary, archival no-op, expiry markers — инвариант #26) |
| **S3-P13** | V-43 (snapshot commitment verify + NotFreshDatabase), V-44 (replay-fallback документирован) |
| **S3-P14** | V-43..V-47 (документирование митигаций этого раздела; regression 26 инвариантов — `docs/stage3/INVARIANTS_ENFORCED.md`) |
| **AI-P07** | V-MCP-01/02 (= ARCHITECT V-43/V-44): подпись+сессия на write-tools, rate-limit/pagination/caps, bounded EventBus-кадры (§5c) |

### 6.2e Prompt → Vector Mapping (Stage 4, добавлено S4-VER-P01)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S4-core-P01** | V-53/V-54 (JSON-RPC/WS fail-closed, typed errors, token bucket/connections), fuzz `jsonrpc_decode` |
| **S4-core-P02** | V-53 adjacent (HD wallet — подпись вне узла; keystore isolation), V-23/V-27 regression (Ledger feature-gated) |
| **S4-core-P03** | V-53 adjacent (SDK/RpcClient не хранит node keys), determinism devnet_core |
| **S4-core-P04** | V-53 (`sc_devnetMine` → `-32044` на обычном узле), devnet-only keys/timestamp |
| **S4-core-P05** | V-53 (explorer REST 405 на write, cache honesty), V-58 adjacent (O(1) поиск по индексам S3-P09) |
| **S4-core-P06** | V-57 (faucet quotas/captcha/mainnet fail-closed) |
| **S4-core-P07** | V-58 (indexer reorg Phase A/B, format guard), V-ACP-01 projections |
| **S4-core-P08** | V-53/V-55/V-57 мониторинг (`*_available` honest markers) |
| **AI-P05** | V-53 adjacent (agent SDK, TypeScript/Python canonical JSON), V-56 adjacent |
| **AI-P06** | V-53/V-55 (`agent_*` live, session/TTL, keyless typed errors) |
| **AI-P07** | V-55 (= V-MCP-01/02), V-54 adjacent (rate-limit/pagination/caps/bounded history) |
| **AI-P08** | V-56 (real EscrowVault, lifecycle, height timeout) |
| **AI-P09** | V-56 (ACP relay client bindings, direct-vs-relay differential) |
| **S4-ui-P01..P04** | V-59/V-60 (SPA escaping, CORS, axe/vitest, exact npm pins, design tokens) |
| **S4-res-P01** | V-48/V-49/V-50 (wire snapshot: commitment-first, caps, freshness) |
| **S4-res-P02** | V-45/V-48..V-50 adjacent (wire witness v1 + scoring), `state_witness_decode` fuzz |
| **S4-res-P03** | V-51/V-52 (witness v2 stateless VM, gas-bound) |
| **S4-res-P04** | V-23/V-27/V-46 adjacent (wallet crate, LevelDB window closed, ops-packaging) |
| **S4-VER-P01** | V-53..V-60 (документирование Surface + regression 30 инвариантов — `docs/stage4/INVARIANTS_ENFORCED.md`) |

### 6.2f Prompt → Vector Mapping (Stage 5, S5-VER-P01)

| Prompt | Векторы, которые он mitigates |
|--------|------------------------------|
| **S5-core-P01** | V-66 (SCIP signaling spam / forged activation / revocation / reorg of closed window; #35) |
| **S5-core-P02** | V-66 adjacent (SCIP-4 tail emission activation gate) |
| **S5-core-P03** | V-63 (base-fee manipulation via gas-spam; #20/#31 fee invariant live) |
| **S5-core-P04** | V-61 (threshold key holder / premature decryption; sealed envelope tamper/replay/oversize; #34 ciphertext commitment) |
| **S5-core-P05** | V-62 (bundler censorship / centralization; #32 UserOp isolation, #33 solvency pre-check) |
| **S5-core-P06** | V-64 (paymaster quota / sponsor abuse; расширение V-48; live `agent_sponsorTx`) |
| **S5-core-P07** | Staking deposit abuse surface (min/max, `stake/` namespace, SCIP-7; PoS vectors → Stage 7) |
| **S5-mcp-P01/P02** | V-55/V-MCP-01/02 extension (11 tools / 7 resources, fee/userop subscription, opt-in streamable HTTP) |
| **S5-acp-P01** | V-65 (poisoned relay / relay-subnet eclipse; ADR-0034) |
| **S5-acp-P02** | V-65/V-56 adjacent (multi-node P2P agent devnet, fee-aware ACP quotes) |
| **S5-ui-P01..P03** | V-59 adjacent (fee/AA UX, mobile PWA strategy, egui a11y roadmap) |
| **S5-VER-P01** | V-61..V-66 консолидация, 35/35 инвариантов, amendment-first аудит, determinism checklist |

### 6.3 Coverage Matrix

| STRIDE Category | Covered by Stage 0 | Covered by Stage 1 | Covered by Stage 1.5 | Covered by Stage 2 | Added by Stage 3/4 | Residual (deferred) |
|-----------------|--------------------|--------------------|----------------------|--------------------|---------------------|---------------------|
| **Spoofing** | P05 (chain_id), P13 (peer limits) | S1-P14 (network_id HELLO), S1-P15 (bech32 HRP) | — | V-24 (Noise XX + Ed25519 node_id auth), V-01 (multi-source bootstrap + scoring), V-16 (DNSSEC), V-17 (per-IP cap + scoring) | V-43 (snapshot forging), V-45/v2 witness proofs, V-48 (wire snapshot eclipse), V-53 (RPC write), V-55/V-56 (MCP session / ACP relay auth), V-59 (CORS) | V-06 (long-range → Stage 7) |
| **Tampering** | P06 (serialization), P07 (txid), P08-P09 (difficulty/time) | S1-P06 (state_root), S1-P08 (tx_root), S1-P05 (consensus_version), S1-P16 (headers) | V-18 (reentrancy guard), V-19 (checked arith + modexp + MAX_CODE_SIZE), V-21 (wasmi sandbox + host whitelist + gas) | V-24 (AEAD transport — сообщения не модифицируемы без детекта) | V-43/V-46/V-47 (snapshot/crash/pruning), V-51 (witness v2 proofs), V-56 (escrow #24), V-58 (indexer reorg), V-59/V-60 (XSS/npm pins) | V-07 (nothing-at-stake → Stage 7) |
| **Repudiation** | P07 (txid commitment) | — | Receipts (#18): audit trail каждого VM-call | — | V-25 (snapshot commitment), V-29 (ACP nonce #25), V-55 (signed MCP envelope) | — |
| **Information Disclosure** | P04 (keystore), P15 (config) | S1-P07 (witness minimality) | — | V-24 (P2P трафик зашифрован; MEV sniffing на relay-слойе закрыт) | V-44 (withholding → replay fallback), V-53 (typed errors без секретов), V-58 derived-only projections, V-59 (SPA escaping) | V-08, V-10 (MEV: v1 sealed mempool с trusted holder — V-61; полное устранение → DKG Stage 6+) |
| **Denial of Service** | P12 (size limits), P13 (rate limiting), P14 (mempool) | S1-P17 (RBF limits), S1-P18 (inbox bounded) | V-20 (storage cap 1MB + block gas limit 1M), V-21 (memory/stack/depth caps) | V-14 (token bucket + scoring), V-15 (scoring ban ladder), V-17 (conn cap + scoring), V-41 (gossip dedup) | V-47/V-49/V-52 (prune/chunk/witness caps), V-54 (RPC/WS), V-55 (MCP caps/-32029), V-57 (faucet quotas), **V-62/V-63/V-64/V-65** (bundler caps, base-fee bound, paymaster quota, relay bucket) | V-09 (censoring → Stage 7); global state growth без rent → Stage 5+ |
| **Elevation of Privilege** | P05 (nonce), P10 (genesis) | S1-P01 (grant flag), S1-P05 (version enforce) | V-21 (sandbox: no host I/O вне whitelist) | — | V-53 (signing off by default), V-55/V-56 (session/escrow fail-closed), V-60 (npm audit), **V-61/V-66** (key holder / monotone SCIP registry) | V-05 (51% → monitoring), V-23 (key compromise → Stage 5 AA/session keys; key rotation Stage 6+) |

### 6.4 Mitigations → Test Coverage Map

Каждый вектор привязан к конкретному тесту. Если тест отсутствует — помечен как **gap**.

| Вектор | Модуль/Функция | Тест | Статус |
|--------|---------------|------|--------|
| V-01 (Eclipse) | discovery (multi-source) + peer scoring + pool per-IP cap + rate_limiter | `tests/net_peer_scoring.rs` (3), `tests/net_helpers.rs` (bootstrap); regression: `tests/network.rs::real_network_three_nodes`, `tests/rate_limit.rs` | ✅ D01 + BUG-S1-005 + **S2-P11/P12/P17** |
| V-02 (Partition) | sync_engine ≥3 peers + Noise transport | `tests/sync_engine.rs`, `tests/sync_headers.rs` (regression); `tests/net_noise_handshake.rs` (encrypted sessions) | ✅ D01 + **S2-P19** |
| V-03 (Selfish mining) | consensus/monitoring | gap: нет теста на orphan rate | ⚠️ gap |
| V-04 (Time-warp) | consensus (MTP, retarget) | `tests/time.rs::mtp_rejection`, `tests/time.rs::future_timestamp_rejection`; `tests/block_executor.rs::rejects_timestamp_*` | ✅ D01 + S1-P12 |
| V-05 (51% attack) | consensus (difficulty) | `tests/pow.rs::mining_and_validation`; `tests/block_executor.rs::rejects_proof_of_work_above_target` | ✅ D01 + S1-P12 |
| V-06 (Long-range) | N/A (PoS, Stage 7) | N/A | Deferred |
| V-07 (Nothing-at-stake) | N/A (PoS, Stage 7) | N/A | Deferred |
| V-08 (MEV frontrunning) | N/A (Stage 5) | N/A | Deferred |
| V-09 (MEV censoring) | N/A (Stage 7) | N/A | Deferred |
| V-10 (MEV sandwich) | N/A (Stage 5) | N/A | Deferred |
| V-11 (Cross-chain replay) | consensus (chain_id) + network (HELLO) | `tests/network_id.rs::foreign_network_id_is_rejected_and_banned`; proptest `chain_id_validation` | ✅ S1-P14/S1-P19 |
| V-12 (Intra-chain replay) | mempool (nonce) | `tests/double_spend.rs::double_spend_rejected` | ✅ D01 |
| V-13 (OOM) | network (framing) + serialize (bounds-checked readers) | unit-тесты `src/network/`, `src/mempool/`; soak S1-P19 (fuzz) | ✅ Stage 0 + S1-P19 |
| V-14 (Spam txs) | rate_limiter (token bucket, S2-P16) + peer scoring + mempool (cap) | `tests/net_rate_limit_integration.rs` (2), `rate_limiter.rs` unit; regression: `tests/two_clients.rs` | ✅ D01 + **S2-P16/S2-P17** |
| V-15 (Invalid blocks) | peer scoring (invalid_blocks factor + ban ladder) + HeaderCache + block_executor | `tests/net_peer_scoring.rs::malicious_peer_banned_after_configured_invalid_block_threshold`, `::persistent_ban_survives_restart_via_network_json`; regression: `tests/block_executor.rs`, `tests/sync_headers.rs` | ✅ **S2-P17** (gap ban-after-N закрыт) |
| V-16 (DNS poisoning) | discovery (DNSSEC + hard-coded IPs + ADDR gossip) | `tests/net_helpers.rs` (multi-source bootstrap); discovery unit (dnssec policy) | ✅ **S2-P11** (gap закрыт) |
| V-17 (Sybil) | pool per-IP-range cap + peer scoring + rate_limiter | `tests/net_peer_scoring.rs` (3), `tests/net_rate_limit_integration.rs` (2), pool unit (per-IP reject); regression: `tests/rate_limit.rs` | ✅ **S2-P12/S2-P16/S2-P17** (gap connection limits закрыт) |
| V-18 (Reentrancy) | vm-wasm (call_stack + `non_reentrant` ABI) + core limits | `tests/vm_reentrancy_attack.rs::reentrancy_attack_end_to_end_is_rejected`; vm-wasm `tests/reentrancy_and_limits.rs::self_call_with_non_reentrant_abi_is_rejected`, `::cross_contract_reentrancy_is_rejected` | ✅ S1.5-P13/P17 |
| V-19 (Integer overflow) | core limits (MAX_CODE_SIZE) + precompiles (modexp) + Rust checked arith | `tests/reentrancy_and_limits.rs::create_code_size_over_limit_rejected`; `tests/precompiles.rs::modexp_*` (10) | ✅ S1.5-P11/P13 |
| V-20 (Storage exhaustion) | vm-wasm storage_write (1MB cap) + block gas limit | `tests/reentrancy_and_limits.rs::storage_cap_at_limit_accepted`, `::storage_cap_exceeded_rejected`; `tests/vm_gas_exhaustion.rs`; `tests/contract_storage.rs` (>1MB → Failed) | ✅ S1.5-P13/P15 |
| V-21 (Code injection) | wasmi sandbox + host whitelist + gas metering + resource limits | `tests/reentrancy_and_limits.rs::memory_*`, `::runaway_recursion_hits_stack_limit`; `tests/events_and_receipts.rs::register_code_rejects_invalid_wasm`; `tests/gas_metering.rs`; fuzz `differential_wasmi_vs_wasmtime.rs` | ✅ S1.5-P06/P09/P10/P16 |
| V-22 (Compromised build) | CI/CD (P24) | gap: GitHub Actions run не верифицирован | ⚠️ gap (→ first v* tag) |
| V-23 (Key compromise) | wallet (keystore) | unit-тесты wallet | ✅ Stage 0 |
| V-24 (MITM) | noise (XX handshake + ChaCha20-Poly1305 + Ed25519 node_id auth) | `tests/net_noise_handshake.rs` (4: roundtrip, MITM NodeId mismatch drop, unpinned TOFU); crate unit-тесты noise/*; fuzz `noise_handshake.rs` (CI-side) | ✅ **S2-P07/S2-P08/S2-P09** (deferred → mitigated) |
| V-25 (Validator collusion) | N/A (Stage 7) | N/A | Deferred |
| V-26 (Testnet low-diff) | consensus (chain_id) | `tests/pow.rs::mining_and_validation` | ✅ D01 |
| V-27 (Keystore theft) | wallet (AES-GCM) | unit-тесты wallet | ✅ Stage 0 |
| V-28 (Config leakage) | config (P15) | gap: нет теста на secrets в config | ⚠️ gap |
| V-29 (Genesis manipulation) | consensus (hash) | `tests/common/mod.rs::genesis_validation`; panic-guard при mismatch | ✅ D01 |
| V-30 (Nonce manipulation) | mempool (nonce) | `tests/double_spend.rs` | ✅ D01 |
| V-31 (Genesis key) | consensus (load_genesis pubkey-only) + SCIP-0001 | `tests/genesis_key.rs` (hash без секрета в коде, pubkey-only genesis.json, seed regression-guard); offline key — pre-mainnet ops (SCIP-0001); keygen tooling: `examples/generate_offline_genesis_key.rs` (2026-10-14) | ✅ code (S1.5-P01); ⚠️ ops (→ mainnet freeze) |
| V-32 (Grant blocks) | consensus (validate_chain) + Config flag | `tests/grant_flag.rs` (4 теста), `tests/emission.rs`, `tests/block_executor.rs::grant_block_needs_the_opt_in_flag` | ✅ S1-P01 |
| V-33 (Release pipeline) | CI/CD (D03 fix + BUG-S1-001) | run 38071514479 (v0.0.1-rc1) green: 6 builds + SLSA L3 + cosign + SHA256SUMS; cosign verify-blob OK, slsa-verifier PASSED @ a830c51 | ✅ BUG-S1-001 (2026-10-10) |
| V-34 (Headers-first poisoning) | network/sync.rs + consensus | `tests/sync_headers.rs::new_node_syncs_20_blocks_via_headers_first`, `::equal_chain_reports_nothing_better`, `::longer_fork_resolved_via_headers_first` | ✅ S1-P16 |
| V-35 (state_root manipulation) | core state/sparse_merkle + block_executor + config gate | `tests/state_root.rs::tampered_state_root_is_rejected_by_the_second_node`, `::committed_state_root_chain_passes_on_a_second_node`, `::zero_state_root_chain_rejected_without_the_opt_in_flag`, `::grant_and_mined_blocks_commit_real_state_roots`; core `tests/state_root.rs::tamper_state_root_rejected`, `::zero_state_root_rejected_without_opt_in`, `::proptest_root_consistent`; `tests/block_executor.rs::rejects_state_root_that_does_not_match_the_applied_state`, `::rejects_zero_state_root_when_commitment_required` | ✅ S1-P06/P12/P19 + **BUG-S1-002 (SCIP-0002, 2026-10-11)** |
| V-36 (Witness spoofing) | core state/witness + sparse_merkle (root_after_updates) | core `tests/witness.rs::tampered_balance_rejected`, `::proptest_tamper_detected`, `::wrong_parent_root_rejected`, `::witness_contains_only_touched_addresses`, `::forged_state_root_rejected`, `::untouched_account_tamper_in_post_commitment_rejected`, `::zero_state_root_on_non_genesis_rejected`, `::missing_touched_address_rejected`, `::genesis_zero_state_root_is_tolerated`, `::proptest_forged_state_root_rejected`; core `sparse_merkle.rs::root_after_updates_*` (8 unit + proptest) | ✅ S1-P07 + **BUG-S1-003 (2026-10-11)** |
| V-37 (tx_root manipulation) | core serialize + block_executor | core `tests/merkle.rs::empty_txids_returns_zero`, `::two_txids_pair_hash`, `::three_txids_odd_duplication`, `::proptest_deterministic_root`; `tests/block_executor.rs::rejects_wrong_tx_root` | ✅ S1-P08/P12 |
| V-38 (consensus_version downgrade) | governance/scip + consensus_manager | `tests/consensus_version.rs::stale_consensus_version_rejected`, `::future_consensus_version_rejected`, `::correct_consensus_version_accepted`; `tests/block_executor.rs::rejects_stale_consensus_version` | ✅ S1-P05/P12 |
| V-39 (Network confusion) | protocol HELLO + genesis | `tests/network_id.rs::foreign_network_id_is_rejected_and_banned`; proptest `crates/strangecoin-core/tests/consensus_proptest.rs::chain_id_validation` | ✅ S1-P14/P19 |
| V-40 (RBF fee-war DoS) | mempool RBF | `tests/rbf.rs::rbf_replacement_emits_tx_rejected`, `::rbf_replacement_with_lower_feerate_rejected`, `::rbf_replacement_chain_is_limited`, `::rbf_replacement_evicts_dependencies`, `::rbf_replacement_is_what_gets_mined`; `tests/double_spend.rs` (регрессия) | ✅ S1-P17 |
| V-41 (SyncEngine flooding) | network/sync_engine | `tests/sync_engine.rs::concurrent_candidates_race_through_one_engine`; unit-тесты `src/network/sync_engine.rs::duplicate_candidate_is_dropped_at_the_inbox`, `::full_pull_lane_drops_without_ban`, `::full_inbound_lane_bans_the_producer`, `::headers_lane_is_separate_from_blocks`; `tests/network.rs::real_network_fast_registration_race` | ✅ S1-P18 |
| V-42 (HRP confusion) | core address (bech32) | core `src/address.rs::test_round_trip`, `::test_checksum_error`, `::test_hrp_validation`, `::test_network_id_hrp_mapping`; `tests/two_clients.rs::bech32_address_transfer`; `tests/address_migration.rs::legacy_base64_balances_migrate_to_bech32_on_open` | ✅ S1-P15 |
| V-43 (Snapshot forging) | storage snapshot (`verify_file`/`import`) + CLI | `tests/snapshot_sync.rs` (4 negative + `import_requires_fresh_db`), unit `snapshot.rs` (7 incl. `forged_state_root_is_rejected`) | ✅ **S3-P13** |
| V-44 (Snapshot withholding) | storage snapshot (file-based, no P2P transport) | `tests/snapshot_sync.rs::snapshot_node_catches_up_via_direct_blocks` (replay-fallback); availability residual — mirrors (Stage 4 ops) | ✅ mitigated / ⚠️ availability residual (ADR-0026) |
| V-MCP-01 (= ARCHITECT V-43) | `McpServer` signing + `SessionAuthorizer` + `submit_tx` token gate | `tests/mcp_server.rs::{mcp_response_signature,mcp_write_tool_auth_fail_closed,mcp_determinism_3_nodes}`, `tests/determinism.rs` | green — **AI-P07** |
| V-MCP-02 (= ARCHITECT V-44) | `limits.rs` bucket/caps + `history.rs` + framed transports | `tests/mcp_server.rs::{mcp_resource_size_caps,mcp_eventsubscription_frame_bounded}`, `limits.rs`/`history.rs` unit | green — **AI-P07** |
| V-45 (Witness forgery) | core witness codec + facade verify path | core `tests/witness.rs` (22 incl. golden/negative/proptest), `tests/stateless_light_client.rs` (3) | ✅ S1-P07 + **S3-P11** |
| V-46 (RocksDB crash divergence) | storage rocks.rs (WriteBatch/WAL/schema guard) + migrations | `crates/strangecoin-storage/tests/crash_recovery.rs` (5), `tests/rocks_engine.rs` (guard + crash smoke + batch atomicity), `tests/leveldb_migration.rs` (4) | ✅ **S3-P06/S3-P08/S3-P10** |
| V-47 (Pruning replay weakness) | storage pruning (boundary) + config archival | `tests/pruning.rs` (6), unit `pruning.rs` (7 incl. determinism) | ✅ **S3-P12** (state expiry — SCIP residual) |
| V-ACP-01 (= ARCHITECT V-44 spam / V-45 escrow fraud; **not** Stage-3 V-44/V-45) | AI-P08 real `EscrowVault`: receipt-checked settlement, write-ahead lifecycle store, height-only timeout, ACP rate-limit sub-buckets, relayer subkey isolated from agent/operator keys | `tests/acp_settlement.rs` (3: balance movement + typed failures + restart/timeout), `tests/acp_messages.rs` (8), `crates/strangecoin-net/src/acp/lifecycle.rs` unit (3), `src/storage/acp_lifecycle.rs` unit (2), `fuzz/{acp_settlement_decoder,acp_lifecycle}` (CI-only) | green — **AI-P08**; namespace collision with Stage-3 V-44/V-45 is explicit (see §namespace note) |
| V-48..V-52 (wire snapshot/witness v2) | `crates/strangecoin-net/src/{snapshot,witness,protocol/*}.rs`, core witness v2 + VM verify | `tests/snapshot_wire.rs` (7), `tests/stateless_light_client.rs` (+3 v2), `tests/stateless_vm_differential.rs`, `fuzz/state_witness_decode` (CI-only) | green — **S4-res-P01/P02/P03** (fuzz CI-only) |
| V-53 (RPC write abuse) | `RpcConfig` default-off + typed errors + literal-blocklist fixture check (7 literals; BF-S4-P07) | `tests/rpc_send_raw.rs` (4), `tests/agent_rpc.rs::{keyless_node_fails_closed_and_stubs_stay_typed,agent_methods_contain_no_hardcoded_fixtures}`, `crates/strangecoin-api/tests/explorer_rest.rs::write_methods_are_refused_and_cache_headers_are_honest` | green — **S4-core-P01/AI-P06 (S4-VER-P01 audit)**, инвариант #27 |
| V-54 (WS/batch flood) | `crates/strangecoin-api/src/{rate_limit,server,ws}.rs` | `tests/rpc_rate_limit.rs` (3), `tests/rpc_subscribe.rs` (2), `tests/rpc_eth_read.rs::batch_requests_preserve_order_and_are_bounded` | green — **S4-core-P01 (S4-VER-P01 audit)** |
| V-55 (MCP session abuse) | V-MCP-01/02 §5c + `SessionAuthorizer` + caps | `tests/mcp_server.rs` (15), `crates/strangecoin-mcp/tests/determinism.rs` (2), `fuzz/mcp_determinism` (11 arms, CI-only) | green — **AI-P02/P07 (S4-VER-P01 audit)**, инвариант #28 |
| V-56 (ACP relay spoof/replay) | unified `AcpHandler` + `RealEscrowVault` + lifecycle | `tests/agent_acp_relay.rs` (2), `tests/acp_messages.rs` (8), `tests/acp_settlement.rs` (3), `tests/agents_three_party.rs` (2) | green — **AI-P03/P08/P09 (S4-VER-P01 audit)**, инвариант #29 |
| V-57 (faucet draining) | `src/faucet/rate_limit.rs` (quota + injected clock) | `tests/faucet.rs` (2), unit `src/faucet/rate_limit.rs` (4) | green — **S4-core-P06 (S4-VER-P01 audit)** |
| V-58 (indexer reorg) | `crates/strangecoin-indexer/src/{service,store,schema}.rs` | `tests/indexer.rs` (3) + unit `schema.rs`/`graphql.rs` (format guard + determinism) | green — **S4-core-P07 (S4-VER-P01 audit)**, инвариант #30; FBP — ACP lifecycle projections |
| V-59 (web XSS/CORS) | SPA escaping + `allowed_origins` + design-token gate | CI `web-ui`/`agent-console-web`/`faucet-web` (vitest 21/27/16, axe 0 critical), `tests/{faucet_explorer_e2e,agent_console_e2e}.rs` | green — **S4-ui-P01..P04**; CI-only на хосте |
| V-60 (npm supply-chain) | exact pins + lockfiles + `npm ci`/`npm audit` | CI jobs выше (`npm audit --audit-level=high`, lockfile drift) | green — **S4-ui-P01..P03**; CI-only на хосте |
| V-61 (threshold key holder / premature decrypt) | `core::mempool::encrypted` + node `EncryptedMempool` + `Decryptor` seam + net tag `0x19`/cap `0x80` | `crates/strangecoin-core/tests/encrypted_envelope.rs`, `tests/encrypted_mempool.rs`, fuzz `encrypted_envelope_decode` (CI-only) | green — **S5-core-P04**; DKG residual Stage 6+ |
| V-62 (bundler censorship) | `src/bundler/mod.rs`, `src/mempool/userop.rs`, precompile `0x08` | `tests/account_abstraction.rs::{userop_pool_is_isolated_from_the_transaction_pool,validation_gas_is_bounded_and_bundle_reaches_a_block_receipt}` | green — **S5-core-P05**; включение в списки Stage 6+/7 |
| V-63 (base fee manipulation) | `core::economics::fee_market`, `validate_block_fees`, `decompose_fee` | `tests/eip1559.rs`, `tests/ui_fee_market.rs`, `tests/mcp_server.rs::mcp_economy_parity_with_eth_and_agent_fee_quote` | green — **S5-core-P03**, инвариант #31 |
| V-64 (paymaster quota / sponsor abuse) | `crates/strangecoin-api/src/{methods.rs,paymaster.rs}`, `src/storage/paymaster_quota.rs` | `tests/paymaster.rs` (4), `tests/paymaster_quota.rs` (5), `tests/faucet_paymaster.rs` (4) | green — **S5-core-P06**, инвариант #33; расширение V-48 |
| V-65 (poisoned ACP relay / eclipse) | `crates/strangecoin-net/src/protocol/acp_relay.rs`, `acp_relay` bucket | `tests/acp_relay.rs`, `tests/agents_three_party_multinode.rs` | green — **S5-acp-P01**; relay-majority withholding residual Stage 6+ |
| V-66 (SCIP signaling spam) | `core::governance::scip::ActivationRegistry`, `src/storage/scip_registry.rs` | `tests/scip_signaling.rs` (7), `tests/tail_emission.rs`, `tests/staking.rs` | green — **S5-core-P01**, инвариант #35 |

**Итого gaps:** 2 вектора без полных тестов (V-03, V-28). Из них:
- V-03, V-28 — требуют интеграционных/unit-тестов (не закрыты Stage 1/1.5/2)
- ~~V-15~~ — **closed (S2-P17, 2026-10-28)**: ban-after-N через peer scoring + `tests/net_peer_scoring.rs`
- ~~V-16~~ — **closed (S2-P11, 2026-10-26)**: DNSSEC validation + multi-source bootstrap
- ~~V-17~~ — **closed (S2-P12/S2-P16/S2-P17, 2026-10-28)**: per-IP-range connection cap + scoring + rate-limit bans
- ~~V-24~~ — **closed (S2-P07/S2-P08/S2-P09/S2-P19, 2026-10-26..28)**: Noise XX + AEAD transport + Ed25519 auth; `tests/net_noise_handshake.rs`
- ~~V-31~~ — **closed code-side** (S1.5-P01): тест genesis без секрета в коде; residual ops (offline key) — SCIP-0001 pre-mainnet
- ~~V-22/V-33~~ — **closed** (BUG-S1-001, 2026-10-10): первый release-run на GitHub Actions верифицирован (run 38071514479)
- ~~V-35 zero-root вектор (3)~~ — **closed** (BUG-S1-002, 2026-10-11): zero-root opt-out удалён (SCIP-0002); mainnet/testnet обязателен commitment
- **V-18..V-21 — closed (S1.5-P13/P17, 2026-10-17)**: reentrancy guard, storage cap, code-size cap, sandbox+limits — все с тестами (§3.7)
- Новые V-34..V-42 — все с тестами, gaps нет
- Новые V-43..V-47 (Stage 3, S3-P14) — все с тестами, gaps нет; V-44 availability-residual зафиксирован (wire transport — Stage 4+)
- Новые V-48..V-52 (S4-res-P01/P02/P03) и V-53..V-60 (S4-VER-P01) — все с тестами/кросс-ссылками, gaps нет; fuzz/web-прогоны — CI-only (неверифицируемо с хоста)
- Новые V-61..V-66 (S5-core-P01..P07, S5-acp-P01, S5-VER-P01) — все с тестами/кросс-ссылками, gaps нет; fuzz `encrypted_envelope_decode` / `mcp_determinism` — CI-only

---

## 7. Residual Risks

### 7.1 Risks Deferred to Later Stages

| Risk | Deferred To | Mitigation Status | Impact |
|------|-------------|-------------------|--------|
| MEV (V-08, V-09, V-10) | Stage 5 | No threshold encryption | High |
| ~~Smart Contract Attacks (V-18-V-21)~~ | ~~Stage 1.5+~~ | **Closed S1.5-P13/P17 (2026-10-17)** — см. §3.7; residual ниже в §7.1b | N/A |
| PoS-Specific Attacks (V-06, V-07, V-25) | Stage 7 | No PoS | N/A |
| ~~Network MITM (V-24)~~ | ~~Stage 2~~ | **Closed S2-P07/P08/P09 (2026-10-26..28)** — Noise XX + ChaCha20-Poly1305 + Ed25519 auth; residual: TOFU unpinned first contact + seed-derived ephemeral trade-off (§3.8 V-24) | N/A |
| Account Abstraction (V-23) | Stage 5 | No social recovery | Medium |
| Inclusion Lists (V-09) | Stage 7 | No censorship resistance | Medium |
| Light client / SPV (V-36 wire) | Stage 3+ | Witness API только в ядре, не в протоколе (stateless validation wire — Stage 3) | Medium |
| TLA+ model: Verkle/state root/reorg | Stage 1 (spec update) | `docs/spec/README.md`: свойства state root/reorg — вне scope skeleton | Low |
| ~~Gossip/Noise/Erlay~~ | ~~Stage 2~~ | **Closed S2-P13/S2-P14/S2-P15/S2-P07..P09 (2026-10-26..28)** — INV gossip, compact blocks, Erlay reconciliation, Noise transport | N/A |
| TLA+ formal verification of network protocol | Stage 6 | Stage 2 не расширяет TLA+ для network (residual зафиксирован в `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md`) | Medium |

### 7.1b Stage 1.5 Residual Risks (после закрытия V-18..V-21)

| Risk | Deferred To | Mitigation Status (Stage 1.5) | Impact |
|------|-------------|-------------------------------|--------|
| Block-STM (parallel execution) | Stage 3+ (anti-goal Stage 1.5) | Serial execution; parallel re-execution может изменить interleaving gas/receipts — требует deterministic parallelISM design | Medium |
| Account Abstraction (social recovery, multisig по телу tx) | Stage 5 | Контракты могут мультиподписывать off-pattern, но protocol-level AA нет | Medium |
| EIP-1559 dynamic base fee | Stage 5 | Сейчас фиксированный block gas limit + fee=0; fee-market DoS-векторы (feespiral) вне scope | Medium |
| State rent / global state cap | Stage 3+ | Per-contract 1MB cap закрывает单体 DoS, но не спам множеством контрактов | Medium |
| Receipts fold в header (light-client receipts) | Stage 2+ | Receipts — derived data + sub-trie proofs; не в header → light clients не могут verify receipts без full node | Low |
| wasmi interpreter 0-days | continuous (fuzz S1.5-P16 + CI) | Differential testing wasmi vs wasmtime; fuzz-таргеты; formally verified VM — Stage 6+ (K-framework obligation) | Medium |
| Контракт-level бизнес-логика (rug-pull, ABI misuse) | Stage 4+ (SDK, audits) | Sandbox не защищает от «легитимно злонамеренного» кода | Medium |

### 7.1c Stage 2 Residual Risks (после закрытия V-24 / V-01 / V-14..V-17 amendments, добавлено S2-P23)

Полный перечень — `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` (S2-P23). Ключевые строки:

| Risk | Deferred To | Mitigation Status (Stage 2) | Impact |
|------|-------------|-----------------------------|--------|
| Snapshot sync | Stage 3 | Нет; новый attack surface (trusting snapshot без полной replay-верификации) | Medium |
| RocksDB migration | Stage 3 | LevelDB остаётся; crash-recovery testing — Stage 3 | Medium |
| Block-STM parallel execution | Stage 3+ | Serial execution; deterministic parallelISM design required | Medium |
| Stateless validation witnesses (wire) | Stage 3 | Witness API в ядре (S1-P07), не в протоколе; witness forgery — Stage 3 attack surface | Medium |
| Erlay minisketch full impl (PinSketch) | SCIP-gated (Stage 3+) | Documented stub (`impl_id=0`); minisketch-rs optional default-off (нет libclang на Windows-хосте) | Low |
| TLA+ формальная верификация network protocol | Stage 6 | `consensus.tla` только для консенсуса; network-протокол не формализован | Medium |
| Seed rotation (автоматическая) | Stage 6+ (или SCIP) | Ручная ротация через network.json; auto-rotation отложена (V-16 residual) | Low |
| Ephemeral из long-term seed (forward-secrecy trade-off) | Continuous (S2-P09 зафиксирован) | Компрометация seed раскрывает записанные сессии узла; reproducibility выбран осознанно | Low |
| Plaintext-клиенты Stage 1.5 несовместимы | До тега `v2.0.0-stage2` (S2-P24) | Единый Noise-транспорт (S2-P19); допустимо до mainnet freeze | Low |

### 7.1d Stage 3 Residual Risks (после закрытия V-43..V-47, добавлено S3-P14)

Полный перечень — `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` (S3-P14). Ключевые строки:

| Risk | Deferred To | Mitigation Status (Stage 3) | Impact |
|------|-------------|-----------------------------|--------|
| Wire snapshot sync (GET_SNAPSHOT P2P) | S4-res-P01 (закрыт) | Noise-XX + capability `Snapshot` + commitment-first + 4-step `verify_bytes` + отдельные bucket'ы; новые векторы V-48/V-49/V-50; withholding → честный fallback на full-replay (несколько независимых источников — ops residual) | Low–Medium |
| Wire witness integration (gossip/sync relay) | S4-res-P02/P03 (закрыт) | v1 relay + v2 stateless VM (`Capability::WitnessV2`), fail-closed proofs/gas; fuzz decoder 15-я цель nightly; остаток — контрактные блоки от v1-пиров и мульти-пировый кворум (ops) | Low–Medium |
| State expiry (dormant accounts из current state) | Stage 3+ (SCIP) | Stage 3 — только touch-tracking маркеры (ADR-0025); удаление current state = consensus-changing | Medium |
| Receipts prune / contract storage prune | Stage 3+ (SCIP) | Receipts — derived, не персистятся; prune-остаток carry-over Stage 1.5/2 | Low |
| Verkle/KZG (вместо SMT) | Stage 3+ (SCIP, ADR-0006) | Stage 3 = witness-over-SMT; замена SMT — consensus-breaking | Medium |
| Block-STM parallel execution | Stage 3+ | Serial execution; anti-goal Stage 3 (prompt §6) | Medium |
| State rent / global state cap | Stage 3+ (SCIP) | Per-contract 1MB cap; глобальный рост не стягивается | Medium |
| Persistent SMT (trie-узлы в DB) | Stage 3+ (ADR-0024 residual) | State root recompute in-memory; rebuild-from-chain — авторитет (#1) | Low |
| Erlay minisketch full impl (impl_id=1) | SCIP-gated (carry-over Stage 2) | Stub `impl_id=0` (ADR-0021) | Low |
| TLA+ формальная верификация network protocol | Stage 6 | `consensus.tla` только консенсус (carry-over Stage 2) | Medium |
| SCIP-0001 + ops-gates BUG-S1-013/015 | mainnet freeze | Human ops; НЕ блокируют Stage 3/4 (carry-over) | High (pre-mainnet) |

### 7.1e Stage 4 Residual Risks (после всех треков, добавлено S4-VER-P01)

Полный перечень — `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` (S4-VER-P01). Ключевые строки:

| Risk | Deferred To | Mitigation Status (Stage 4) | Impact |
|------|-------------|-----------------------------|--------|
| Paymaster / AA / social recovery (V-23) | Stage 5 | Historical Stage 4 snapshot: `agent_sponsorTx` и stubs → typed `-32601`; no bundler/paymaster. S5-core-P05/P06 закрыли AA + live paymaster (ADR-0041/0032); актуальный статус — `docs/stage5/THREAT_MODEL_STAGE5.md` | Medium |
| EIP-1559 dynamic base fee / fee split (#20) | Stage 5 (SCIP) | **Closed S5-core-P03**: `FEE_SC_PER_GAS` удалён, `decompose_fee`/`validate_block_fees` live (V-63, #31); fee-spiral tuning — ops/SCIP | Low |
| Threshold encryption mempool (V-08/V-10) | Stage 5 / 6+ | **v1 closed S5-core-P04** (V-61, #34): sealed/reveal + ciphertext-commitment; DKG — Stage 6+ residual | Medium |
| Mobile UI / Go/Java/C++ SDK | Stage 5+ / 6+ | **Mobile strategy closed S5-ui-P03** (ADR-0033 PWA-first); полный native impl + Go/Java/C++ SDK — Stage 6+ | Low |
| ACP-over-gossip relay / ZK-ACP | Stage 5+/6 | **Relay closed S5-acp-P01** (V-65, ADR-0034); relay-eclipse/ZK-ACP (ADR-0035) — Stage 6+ | Medium |
| MCP spec upgrade / WIT Component Model | Stage 5+ | **Decision closed S5-mcp-P02** (opt-in 2025-03-26 streamable HTTP); OAuth 2.1 / WIT — Stage 6+ | Low |
| ACP lifecycle indexer projections на reorg | Stage 5+ | Derived UI, не ревертируются (ADR-0024 Amendment C; FBP в `docs/spec/indexer.md`) | Low |
| Indexer v1 БД | Stage 5+ | `INDEXER_FORMAT_VERSION=2` fail-closed → regenerate, не миграция | Low |
| JSON-RPC публичный порт / WS flood | Stage 5+ ops | Opt-in + loopback + typed errors + buckets; auth/TLS — reverse-proxy | Low–Medium |
| Faucet draining / hot-wallet | Stage 5+ ops | UTC-день квоты + captcha + balance-floor; WAF — ops | Low–Medium |
| Web axe / CORS / npm supply-chain | Stage 5+ CI/ops | axe 0 critical (jsdom, color-contrast off), lockfile pins, `npm audit` CI-only | Low |
| Verkle / state expiry / prune / state rent | Stage 5+ (SCIP) | Carry-over Stage 3; witness v2 over SMT | Medium |
| Block-STM / TLA+ network / external audit / K-framework | Stage 6+ | Serial execution; `consensus.tla` — только консенсус | Medium |
| Peer scoring weights / seed rotation / TOFU | Stage 4+/6 | Config/ops, не consensus (V-16/V-17 carry-over) | Low |
| SCIP-0001 + ops-gates BUG-S1-013/015 | mainnet freeze | Human ops; regtest/devnet scope | High (pre-mainnet) |

### 7.1f Stage 5 Residual Risks (после всех треков, S5-VER-P01)

Полный консолидированный перечень — `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`; ключевые строки:

| Risk | Deferred To | Mitigation Status (Stage 5) | Impact |
|------|-------------|-----------------------------|--------|
| DKG для threshold keys (V-61) | Stage 6+ | v1 trusted node-derived key holder; при компрометации seed возможна ранняя расшифровка | Medium |
| Bundler decentralization / inclusion lists (V-62) | Stage 6+/7 | opt-in bundler с детерминированным отбором; глобальный anti-censorship — нет | Medium |
| Global paymaster/bundler reputation, slashing (V-64) | Stage 6+/7 | локальная квота/rate/floor на admission; on-chain postOp не завершён (node-side v1) | Medium |
| Relay-majority withholding / relay reputation (V-65) | Stage 6+ | best-effort доставка без ack, source-sig на каждом hop, `acp_relay` bucket | Medium |
| Batch auctions / PBS / multidimensional fees | Stage 6+ research | ROADMAP: research, не реализация | Low |
| ZK-ACP (ADR-0035), Go/Java/C++ SDK, полная mobile (ADR-0033) | Stage 6+ | PWA-first strategy + responsive spike; native wrapper/offline keystore/push — нет | Low |
| TLA+ network/ACP spec, PoS Stage 7, внешний аудит | Stage 6 / 7 | `consensus.tla` — только консенсус; `ValidatorDeposit` — skeleton, `pos_active:false` | Medium |
| SCIP-0001 ceremony, BUG-S1-013/015 | mainnet freeze | Human ops; НЕ блокируют Stage 5 | High (pre-mainnet) |

### 7.2 Risks Accepted (Stage 0 + Stage 1)

| Risk | Reason | Mitigation |
|------|--------|------------|
| Selfish mining (V-03) | PoW inherent risk; no finality gadget | Monitoring + alert |
| 51% attack (V-05) | Small network; low hash rate | Monitoring + alert |
| Testnet 51% (V-26) | Low testnet difficulty by design (fast blocks); chain_id protects mainnet | **Obligation: retarget hardening via SCIP post-mainnet-freeze + Stage 6 audit; testnet residual accepted** |
| Weak password (V-27) | User responsibility | PBKDF2 ≥210k iters |
| ~~Plaintext P2P (V-24)~~ | ~~Noise Protocol deferred to Stage 2~~ **closed S2-P07/P08/P09/P19 (2026-10-26..28)**: единый Noise-транспорт; residual TOFU — §3.8 V-24 | Noise XX + AEAD + Ed25519 auth |
| Genesis key from public string (V-31) | Testnet/regtest only; secret removed from code (S1.5-P01); pubkey remains burned | **Obligation: offline key + SCIP-0001 before mainnet freeze** |
| Grant blocks (V-32) | Flag-gated (S1-P01); must stay off on mainnet | Flag default false + tests |
| Release pipeline (V-33) | ~~Workflow fixed (D03); GitHub Actions run pending~~ **closed 2026-10-10 (BUG-S1-001)**: run 38071514479 green, cosign/SLSA verified | First-run evidence: REPRODUCIBLE_BUILDS.md §Verified Release Runs |
| cargo-fuzz не запускается на dev-хосте (Windows, нет MSVC/ASan) | ASan unsupported on `x86_64-pc-windows-gnu`; no MSVC; libFuzzer needs clang/MSVC | Fallback soak runner (S1-P19) нашёл и закрыл OOB-баг; измеренный 10-min soak clean (2026-10-09). **Obligation закрыта (BUG-S0-023, 2026-10-09): job `fuzz-canonical-decode` — cargo-fuzz 600s на Linux CI, каждый push/PR**; residual — результат первого CI-прогона |
| Zero state_root tolerated (opt-in no commitment) | Явное поведение для совместимости | Узлы с enforced commitments отклоняют zero root; документировано |
| RBF при fee=0 (feerate = proxy по размеру) | Fee market — Stage 5 | RBF_MIN_DELTA + MAX_RBF_REPLACEMENTS + rate limiter |
| ~~DNS poisoning (V-16)~~ | ~~Stage 0 residual~~ **closed S2-P11 (2026-10-26)**: DNSSEC validation (hickory-resolver) + multi-source bootstrap + hard-coded IPs | DNSSEC policy reject не-Secure answers; `tests/net_helpers.rs` |

### 7.3 Risk Acceptance签字

- [x] Security team reviewed residual risks (self-review S1-P21 per ARCHITECT3 §17)
- [ ] Accepted risks documented in ADR (if needed) — genesis key obligation фиксирована в D02/STAGE0_SUMMARY
- [x] Monitoring plan expanded for Stage 1 surfaces (§8)
- [x] Stage 1+ roadmap includes mitigation for high-impact deferred risks (Noise Stage 2, fee market Stage 5, PoS Stage 7)

---

## 8. Monitoring Plan

### 8.1 What to Monitor (Stage 0 + Stage 1)

| Metric | Threshold | Alert Level | Action |
|--------|-----------|-------------|--------|
| Active peers | < 8 outgoing | Warning | Check seed nodes, network config |
| Orphan/stale block rate | > 10% | Critical | Investigate selfish mining |
| Invalid block rate per peer | > 5 in 10 min | Ban | Ban peer, investigate |
| Mempool size | > 80% capacity | Warning | Evict low-fee txs |
| Reorg depth | > 3 blocks | Critical | Investigate potential attack |
| Timestamp drift | > 1 hour from MTP | Warning | Check time sync |
| Hash rate concentration | Single miner > 33% | Critical | Alert community |
| TX time-to-inclusion | > 10 blocks | Warning | Check for censorship |
| Failed decrypt attempts | > 10 in 1 min | Warning | Potential brute-force |
| Chain tip divergence | > 1 block from peers | Warning | Check network partition |
| StateRootMismatch / TxRootMismatch rejects | > threshold / spike | Critical | Investigate state manipulation or desync |
| Consensus version rejects | Any on live network | Critical | Downgrade attempt or misconfigured peer |
| HELLO network_id mismatches | Spike in bans | Warning | Recon or misconfiguration |
| Headers rejected (PoW/parent fail) | Spike per peer | Warning | Header poisoning (V-34) |
| RBF replacements per sender | Anomalous rate | Warning | Fee-war DoS (V-40) |
| SyncEngine inbox full / drops | Recurring | Warning | Inbox flooding (V-41) |
| Soak runner (canonical decode) | Non-zero exit / panic | Critical | Decoder regression — security issue |
| ReentrancyDetected rejects | Spike per contract | Warning | Attack on contract or guard regression (V-18) |
| Storage cap rejects (per contract) | Any sustained rate | Warning | Storage exhaustion attempt (V-20) |
| OutOfGas / Failed receipt rate | Anomalous vs baseline | Warning | Malicious or broken contract (V-21); check gas weights |
| Block gas limit rejects | Spike | Warning | Gas-limit DoS or mispriced weights (invariant #15) |
| wasmi trap (non-OutOfGas, unexpected) | Any | Critical | Sandbox escape attempt or interpreter bug (V-21) |
| Noise handshake failures | Spike per peer/period | Warning | MITM attempt or protocol drift (V-24) |
| NodeId mismatch drops | Recurring | Warning | MITM or misconfigured peer keys (V-24) |
| Noise `Replay` detects | Any sustained | Critical | Replay attack or nonce desync (V-24, invariant #16 ext) |
| Rate-limit bans (token bucket) | Spike per IP range | Warning | Spam flood / Sybil (V-14/V-17, invariant #17 ext) |
| Scoring bans (warn/temp/persistent) | Any on live network | Warning | Malicious peer or scoring misconfiguration (V-15/V-17) |
| Erlay fallback rate (full relay) | Sustained high | Warning | Sketch mismatch DoS or impl drift (ADR-0021) |
| DNSSEC validation failures | Spike | Warning | DNS poisoning attempt (V-16) |
| Per-IP-range connection rejections | Spike | Warning | Sybil connection flood (V-17) |
| JSON-RPC write rejects (`-32040/-32041/-32042/-32601`) | Spike per IP | Warning | Write-surface abuse / signing bypass attempt (V-53, #27) |
| RPC rate-limit (`-32045`) / connections (`-32046`) / batch (`-32602`) | Sustained | Warning | HTTP/WS flood (V-54) |
| MCP `-32002/-32029/-32030`, resub-hint rate | Spike per client_key | Warning | Session abuse / slow consumer (V-55, V-MCP-01/02) |
| ACP `AcpReject::{Replay,Escrow,Lifecycle}` / relay `-32050` | Any sustained | Critical | Replay / escrow fraud on direct+relay (V-56, #29) |
| Faucet quota rejects / hot-wallet balance | Any sustained / below floor | Warning | Draining attempt (V-57) |
| Indexer tip lag vs node tip / reorg events | > 3 blocks | Warning | Derived-data distortion (V-58, #30) |
| Web axe-critical / CORS rejects / i18n parity | Any critical | Warning | XSS/CORS/regression in SPA (V-59) |
| npm audit findings / lockfile drift | Any high | Critical | Web supply-chain compromise (V-60) |
| Snapshot/witness wire violations | Spike per peer | Warning | V-48..V-52 regression (S4-res-P01..P03) |
| Reveal-invalid rate / `SealedPending` age | Any sustained / > N blocks | Warning | V-61 premature decrypt / invalid-decrypt / stuck carrier |
| `base_fee_per_gas` vs floor, `validate_block_fees` rejects | Spike | Warning | V-63 base-fee manipulation / gas-spam |
| Paymaster `-32020/-32021/-32022`, deposit floor, `postOp` delta | Spike / below floor | Warning | V-64 sponsor abuse / quota bypass |
| `AcpRelayViolation`, relay-path depth, `acp_relay` bucket | Any sustained | Critical | V-65 poisoned relay / eclipse |
| `scip_getScipStatus`, signal density, closed-window conflicts | Any conflict | Critical | V-66 signaling spam / activation tampering |

### 8.2 Monitoring Tools

- **Tracing logs:** structured logging с levels (debug/info/warn/error) — уже в коде
- **EventBus:** BlockApplied/BlockReorged/TxRejected/PeerScoreChanged — подписчики GUI/метрики/тесты (S1-P09)
- **Metrics endpoint:** (Stage 1+) Prometheus-compatible
- **Alerting:** (Stage 1+) integration с monitoring systems
- **Community alerts:** (Stage 2+) Discord/Telegram bot для critical alerts

### 8.3 Incident Response

См. `docs/security/INCIDENT_RESPONSE.md` для detailed incident response plan (актуализирован в S1-P21: Stage 1 alert-источники).

### 8.4 Fuzzing Status (результат S1-P19, свёрнут в S1-P21)

| Item | Status |
|------|--------|
| **Target** | `fuzz/fuzz_targets/canonical_decode.rs` — deserialize_header/block/transaction/transaction_signed на произвольных байтах |
| **Contract** | Каждый вход декодируется или возвращает typed error; panic = crash |
| **cargo-fuzz (libFuzzer+ASan)** | **Не запускается на dev-хосте** (Windows): ASan unsupported на `x86_64-pc-windows-gnu`; MSVC отсутствует; libFuzzer C++ runtime требует clang/MSVC. Детали: `fuzz/README.md` |
| **Fallback** | `cargo run --example canonical_decode_soak` — детерминированный xorshift (garbage + mutated real blocks) |
| **Результат 2026-10-04** | Fallback **нашёл реальный баг за секунды**: OOB panic в `deserialize_block` (bounds в `read_u32_be`/`read_u64_be`, truncated tx-slice при `sig_len`). Исправлено в `crates/strangecoin-core/src/serialize.rs` (bounds-checked readers, `?` propagation, live length check). Post-fix: 15 s smoke clean; 10 s smoke 474,380 inputs / 0 panics (ранее заявленный «10-min / 28,744,131» без записи в verification log — superseded измеренным прогоном ниже) |
| **Результат 2026-10-09 (BUG-S0-023)** | Измеренный **10-минутный** fallback-soak: 25,947,107 inputs / **0 panics** (STAGE1_SUMMARY §3). Coverage-guided 10-минутный прогон теперь на CI: job `fuzz-canonical-decode` (cargo-fuzz 0.13.2, ubuntu-latest, каждый push/PR; crash → fail + upload `fuzz/artifacts/`) |
| **Ongoing monitoring** | Прогон soak после каждого изменения `serialize.rs`; job `fuzz-canonical-decode` на каждый push/PR; результат первого CI-прогона зафиксировать в `fuzz/README.md` и обновить эту секцию |

---

## 9. Review Checklist

### 9.1 Self-review S1-P21 / S1.5-P18 (по ARCHITECT3 §17, security-пункты)

- [x] Threat model: новые векторы Stage 1 (V-34..V-42) задокументированы, митигации добавлены (§5)
- [x] Все 25 векторов из ARCHITECT3.md §6 покрыты (§3.1–§3.9)
- [x] Каждый новый вектор имеет: ID, Name, STRIDE, Description, Mitigation, Stage, Residual Risk, Monitoring + Код/Тест
- [x] Mitigations ссылаются на конкретные промпты (S1-PXX / S1.5-PXX) и тесты
- [x] Residual risks явно отмечены (§7) — включая obligations (genesis key, first tag run, cargo-fuzz on CI)
- [x] Monitoring plan содержит thresholds и actions для Stage 1 поверхностей (§8.1)
- [x] Fuzz-результат S1-P19 свёрнут в Monitoring (§8.4)
- [x] Incident response актуализирован (INCIDENT_RESPONSE.md v3.0)
- [x] Security: fuzzing target добавлен (S1-P19); TLA+ spec — результат D02 в `docs/spec/README.md` (state root/reorg вне scope skeleton — residual §7.1)
- [x] **S1.5-P18:** V-18..V-21 переведены из Deferred в Mitigated с Stage 1.5 Amendment + Код/Тест (§3.7)
- [x] **S1.5-P18:** Coverage Matrix (§6.3) и Mitigations Map (§6.2b) обновлены для Stage 1.5
- [x] **S1.5-P18:** Residual risks Stage 2+ (Block-STM, AA, EIP-1559, state rent) зафиксированы в §7.1b
- [x] **S1.5-P18:** Monitoring plan дополнен VM-метриками (§8.1)
- [x] Инварианты 1-22 enforce по актуализированной таблице `docs/stage1.5/INVARIANTS_ENFORCED.md` (S1.5-P18; №15, №18 — впервые enforced; №19 extension)
- [x] **S2-P23:** V-01/V-02/V-14/V-15/V-16/V-17/V-24 переведены в Mitigated/усилены с Stage 2 Amendment + Код/Тест (§3.1/§3.5/§3.6/§3.8)
- [x] **S2-P23:** Coverage Matrix (§6.3) получила колонку Covered by Stage 2; Mitigations Map (§6.4) обновлён; gaps сокращены до V-03/V-28
- [x] **S2-P23:** Prompt → Vector Mapping Stage 2 (§6.2c: S2-P07..S2-P23) добавлен
- [x] **S2-P23:** Residual risks Stage 3+ (snapshot sync, RocksDB, Block-STM, witnesses, Erlay stub, TLA+ network) зафиксированы в §7.1c + `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md`
- [x] **S2-P23:** Monitoring plan дополнен network-метриками (handshake/NodeId/Replay/rate-limit/scoring/Erlay/DNSSEC — §8.1)
- [x] **S2-P23:** Regression 22 инвариантов — `docs/stage2/INVARIANTS_ENFORCED.md` (22/22, extensions #16/#17)
- [x] **S2-P23:** Network fuzz targets (S2-P21) + интеграционные тесты (S2-P22) — fuzz CI-side (9 targets), tests локально green
- [x] **S3-P14:** Новые векторы Stage 3 (V-43..V-47: snapshot forging/withholding, witness forgery, RocksDB crash divergence, pruning replay weakness) задокументированы с Код/Тест (§5b)
- [x] **S3-P14:** Prompt → Vector Mapping Stage 3 (§6.2d: S3-P06..S3-P14) добавлен; Mitigations Map (§6.4) дополнен V-43..V-47
- [x] **S3-P14:** Residual risks Stage 4+ (wire snapshot, wire witness, state expiry SCIP, Verkle SCIP, Block-STM, SCIP-0001/ops-gates) зафиксированы в §7.1d + `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`
- [x] **S3-P14:** Regression 26 инвариантов (22 baseline + #23..#26) — `docs/stage3/INVARIANTS_ENFORCED.md`
- [x] **S3-P14:** Stage 2 residual §1 сверён со статусом Stage 3 — `docs/stage3/THREAT_MODEL_STAGE3.md` §1b
- [x] **S4-VER-P01:** Новые векторы Stage 4 (V-53..V-60: RPC/WS, MCP session, ACP relay, faucet, indexer, web XSS/CORS, npm) задокументированы с Код/Тест (§5d); V-MCP-01/02 и V-ACP-01 сохранены как кросс-ссылки
- [x] **S4-VER-P01:** Prompt → Vector Mapping Stage 4 (§6.2e), Coverage Matrix (§6.3) и Mitigations Map (§6.4) обновлены; gaps остаются V-03/V-28
- [x] **S4-VER-P01:** Residual risks Stage 5+ (§7.1e + `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md`) и monitoring thresholds (§8.1) зафиксированы
- [x] **S4-VER-P01:** Regression 30 инвариантов (22 baseline + #23..#26 + #27..#30) — `docs/stage4/INVARIANTS_ENFORCED.md`; Stage 4 determinism checklist — `docs/stage4/THREAT_MODEL_STAGE4.md` §3
- [x] **S4-VER-P01:** Stage 3 residual §1 сверён со статусом всех Stage 4 треков — `docs/stage4/THREAT_MODEL_STAGE4.md` §1b
- [x] **S5-VER-P01:** V-61..V-66 (threshold key holder, bundler censorship, base-fee manipulation, paymaster quota abuse, poisoned ACP relay, SCIP signaling spam) задокументированы в §5e + `docs/stage5/THREAT_MODEL_STAGE5.md`
- [x] **S5-VER-P01:** §6.2f, §6.3, §6.4, §7.1f, §8.1 обновлены; gaps остаются V-03/V-28
- [x] **S5-VER-P01:** 35/35 инвариантов (30 baseline + #31..#35) — `docs/stage5/INVARIANTS_ENFORCED.md`, determinism checklist Stage 5
- [x] **S5-VER-P01:** Amendment-first аудит (14/14 doc→code + FBP `a2cc628`) и Stage 6+ residuals — `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`

### 9.2 Stage 0遗留 Review Checklist (D02)

- [x] Все 25 векторов из ARCHITECT3.md §6 покрыты
- [x] Каждый вектор имеет: ID, Name, STRIDE, Description, Mitigation, Stage, Residual Risk
- [x] Mitigations ссылаются на конкретные промпты (P0X) или ADR
- [x] Residual risks явно отмечены
- [x] Monitoring plan содержит thresholds и actions
- [x] Incident response plan написан (см. INCIDENT_RESPONSE.md)
- [x] Документ review'нут согласно ARCHITECT3.md §17 чек-листу
- [x] Все dependency vectors (V-18-V-21, V-06-V-07, V-25) помечены как deferred

---

## 10. References

| Document | Purpose |
|----------|---------|
| `analytics/ARCHITECT3.md` §6 | Source: 25 threat vectors |
| `analytics/ARCHITECT3.md` §17 | PR/threat-model review checklist |
| `analytics/ROADMAP3.md` | Stage requirements (DoD Stage 1 №9: threat model update; Stage 1.5 — регрессия инвариантов) |
| `analytics/prompt-stage0.md` P22 | Original creation prompt |
| `analytics/prompt-stage1.md` D02 | Debt prompt execution |
| `analytics/prompt-stage1.md` S1-P19 | Fuzz target + soak result |
| `analytics/prompt-stage1.md` S1-P21 | Stage 1 threat model update |
| `analytics/prompt-stage1.5.md` S1.5-P18 | Stage 1.5 threat model update (V-18..V-21) |
| `analytics/prompt-stage2.md` S2-P23 | Stage 2 threat model update (V-01/V-02/V-14/V-15/V-16/V-17/V-24) |
| `analytics/prompt-stage3.md` S3-P14 | Stage 3 threat model update (V-43..V-47 — snapshot/witness/RocksDB/pruning) |
| `analytics/prompt-stage4.md` S4-VER-P01 | Stage 4 threat model update v4.0 (V-53..V-60 — RPC/WS/MCP/ACP relay/faucet/indexer/web/npm; regression 30 инвариантов) |
| `analytics/prompt-stage5.md` S5-VER-P01 | Stage 5 threat model update v5.0 (V-61..V-66 — threshold key holder, bundler censorship, base-fee manipulation, paymaster abuse, poisoned ACP relay, SCIP signaling spam; 35/35 инвариантов, amendment-first аудит) |
| `analytics/retro-stage0.md` §4.3, §4.4, §8.2 | Genesis key, Changelog lie, remediation |
| `docs/security/INCIDENT_RESPONSE.md` | Incident response plan (v3.0, Stage 1 alert sources) |
| `docs/stage1/INVARIANTS_ENFORCED.md` | 22 invariants re-audit (S1-P20; historical Stage 1) |
| `docs/stage1.5/INVARIANTS_ENFORCED.md` | 22 invariants Stage 1.5 (S1.5-P18: 21/1, №15/№18 enforced, №19 extension) |
| `docs/stage1.5/THREAT_MODEL_STAGE1_5.md` | Stage 1.5 threat-модель: краткое резюме V-18..V-21 + residual |
| `docs/stage2/INVARIANTS_ENFORCED.md` | 22 invariants Stage 2 (S2-P23: 22/22, extensions #16/#17) |
| `docs/stage2/THREAT_MODEL_STAGE2.md` | Stage 2 network-layer threat-модель: V-01/V-02/V-14/V-15/V-16/V-17/V-24 + residual |
| `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` | Stage 3+ residual risks (snapshot sync, RocksDB, Block-STM, witnesses, Erlay stub, TLA+ network) |
| `docs/stage3/INVARIANTS_ENFORCED.md` | 26 invariants Stage 3 (S3-P14: 22 baseline + #23..#26, extensions #1/#14) |
| `docs/stage3/THREAT_MODEL_STAGE3.md` | Stage 3 storage-layer threat-модель: V-43..V-47 + Stage 2 residual §1 status |
| `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` | Stage 4+ residual risks (wire snapshot/witness, SCIP-gated expiry/Verkle/prune, Block-STM, ops-gates) |
| `docs/stage4/INVARIANTS_ENFORCED.md` | 30 invariants Stage 4 (S4-VER-P01: 22 baseline + #23..#26 + #27..#30, extensions) |
| `docs/stage4/THREAT_MODEL_STAGE4.md` | Stage 4 dev-experience threat-модель: V-53..V-60 + кросс-ссылки V-MCP/V-ACP/V-48..V-52, determinism checklist |
| `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` | Stage 5+ residual risks (AA/EIP-1559, mobile UI, SDK, ACP-over-gossip/ZK, MCP/WIT, indexer FBP, TLA+ network, ops-gates) |
| `docs/stage5/INVARIANTS_ENFORCED.md` | 35/35 инвариантов Stage 5 (30 baseline + #31..#35), amendment-first аудит, determinism checklist, regression counts |
| `docs/stage5/THREAT_MODEL_STAGE5.md` | Stage 5 threat model v5.0: V-61..V-66 + determinism/honesty |
| `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md` | Stage 6+ residuals (DKG, PBS/multidimensional fees, ZK-ACP, SDK, mobile full impl, TLA+ network/ACP, PoS Stage 7, SCIP-0001/ops-gates) |
| `docs/spec/README.md` | TLC model checker результат (D02) |
| `fuzz/README.md` | Fuzz target + soak run log (S1-P19; S1.5-P16 vm-таргеты; S2-P21 network-таргеты) |
| `docs/ADR/0001-secp256k1-vs-ed25519.md` | Cryptographic decisions |
| `docs/ADR/0002-tail-emission-vs-halving.md` | Economic decisions |
| `docs/ADR/0003-hybrid-pow-pos.md` | Consensus decisions |
| `docs/ADR/0006-verkle-trie-vs-smt.md` | State root (V-35) |
| `docs/ADR/0007-tokio-on-stage-1.md` | Async runtime |
| `docs/ADR/0009-events-bus.md` | EventBus (monitoring подписчики) |
| `docs/ADR/0010-sync-engine.md` | SyncEngine inbox (V-41) |
| `docs/ADR/0012-wasm-wasmi-vs-risc-v.md` | WASM runtime decision (V-21) |
| `docs/ADR/0014-gas-metering-strategy.md` | Gas metering (V-20/V-21) |
| `docs/ADR/0015-precompiles-list.md` | Precompiles (V-19 modexp) |
| `docs/ADR/0020-noise-protocol-framework.md` | Noise XX + snow crate (V-24) |
| `docs/ADR/0021-erlay-integration.md` | Erlay mincut reconciliation + fallback |
| `docs/ADR/0022-peer-scoring-algorithm.md` | Peer scoring + ban ladder (V-15/V-17) |
| `docs/ADR/0023-rate-limiting-strategy.md` | Token bucket rate limiting (V-14/V-17) |
| `docs/ADR/0024-storage-schema-and-engine.md` | Storage schema + StorageEngine trait (V-46; аменда ADR-0008) |
| `docs/ADR/0025-state-pruning-strategy.md` | State pruning height-window + archival (V-47; state expiry SCIP) |
| `docs/ADR/0026-snapshot-sync-format.md` | Snapshot sync format commitment-verified (V-43/V-44; wire transport Stage 4+) |
| `docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md` | AI-agent wallet/SDK decisions (V-53 adjacent, HD keys outside node) |
| `docs/ADR/0029-mcp-server.md` | MCP server: signed responses, session auth, caps (V-55/V-MCP-01/02) |
| `docs/ADR/0030-acp-agent-communication-protocol.md` | ACP wire + real escrow settlement (V-56/V-ACP-01) |
| `docs/ADR/0036-web-ui-stack.md` | Web UI pins + a11y/i18n gates (V-59/V-60) |
| `docs/ADR/0032-stage5-paymaster-design.md`, `0033-mobile-ui-strategy.md`, `0034-relayed-acp.md`, `0037..0042` | Stage 5 design decisions (V-61..V-66, #31..#35) |
| `docs/SCIP/scip-0003..0007` | Stage 5 activation proposals (EIP-1559, tail emission, threshold mempool, AA, staking) |

---

**End of THREAT_MODEL.md.**
