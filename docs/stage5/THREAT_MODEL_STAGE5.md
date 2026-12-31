# Stage 5 Threat Model (v5.0)

**Document**: `docs/stage5/THREAT_MODEL_STAGE5.md`
**Version**: v5.0 (S5-VER-P01)
**Date**: 2026-12-24
**Prompt**: S5-VER-P01 (`analytics/prompt-stage5.md:591`)
**Baseline**: `docs/security/THREAT_MODEL.md` v5.0 (V-01..V-61 + V-MCP-01/02 namespace), `docs/stage4/THREAT_MODEL_STAGE4.md` (V-53..V-60)
**Supersedes**: incremental deltas (`S5-core-P05`, `S5-acp-P01`, `S5-core-P07`) in this file.

Нумерация V-61..V-66 закреплена в `analytics/prompt-stage5.md:591` и `docs/security/THREAT_MODEL.md` (highest v4.1 = V-61). `V-MCP-01/02` и `V-ACP-01` остаются в отдельных namespace (§5c / cross-ref V-55/V-56) — с Stage-3 V-43..V-45 не смешиваются.

## Stage 5 Attack Surface

- **Экономика (core, SCIP-gated)**: on-chain signaling (`BlockHeader.scip_signals`, ≥75% cumulative work), tail emission activation (SCIP-0004), EIP-1559 `base_fee_per_gas` + burn/tip (SCIP-0003), threshold-encryption sealed mempool (SCIP-0005), UserOperation mempool + EntryPoint `0x08` + opt-in bundler (SCIP-0006), live paymaster/`agent_sponsorTx` (ADR-0032), `ValidatorDeposit` staking skeleton (SCIP-0007).
- **Agent-economy**: 11 MCP tools / 7 resources + opt-in 2025-03-26 streamable HTTP, fee/UserOp/escrow subscriptions, third-peer ACP wire relay (`0x1A`), fee-aware ACP quotes, multi-node P2P agent devnet, fee/AA UX in egui + three web SPAs.

## V-61..V-66 (STRIDE)

### V-61 — Threshold Key Holder Abuse / Premature Decryption (`S5-core-P04`, ADR-0040, SCIP-0005)

| Поле | Значение |
|------|----------|
| **ID** | V-61 |
| **Название** | Злоупотребление доверенным key holder / преждевременная расшифровка sealed-мемпула |
| **STRIDE** | Information Disclosure / Elevation of Privilege |
| **Описание** | v1 encrypted mempool использует одного доверенного key holder (subkey из node keystore): компрометация ключа/seed или сговор с майнером позволяют расшифровать payload до inclusion+N и вернуть frontrunning (V-8) / sandwich (V-10). Также: forged/malformed sealed-конверт, replay по ciphertext-txid, преждевременный reveal (< H+N), повторный reveal, oversize payload, подмена открытого fee bid. |
| **Stage 5 Mitigation (S5-core-P04, ADR-0040)** | **Mitigated (v1, bounded).** AEAD ChaCha20-Poly1305 (ключ `blake3(NodeKeypair::agent_subkey_seed() \|\| "encrypted_mempool_v1")`, не из config); `txid = blake3(ciphertext \|\| salt)` (#12, dedup/replay pre-decrypt); SCIP-0003 fee floor до decrypt; signature/nonce/balance — только на reveal; height-based `SEALED_REVEAL_DELAY = 2` + node-level carrier uniqueness; изолированный `Decryptor` seam; nonce-commitment + fee-bid binding; malformed/oversize → fail-closed + peer score; invalid-decrypt → честный `SealedInvalid` receipt (не success, майнер не получает fee); opt-in default off, mainnet fail-closed (testnet/regtest opt-in при SCIP-5 registry gate). **Residual (honest):** DKG/threshold ceremony — Stage 6+; при компрометации node seed возможна ранняя расшифровка; PoW без slashing — только потеря fee; stateless witness не покрывает sealed/reveal. |
| **Stage** | S5-core-P04 (Stage 5) |
| **Residual Risk** | Средний (v1 trusted holder) → Stage 6+ DKG |
| **Monitoring** | Reveal-invalid rate, `SealedPending` age > N, malformed-envelope rejects, peer scoring, `encrypted_mode` аудит |
| **Код** | `docs/ADR/0040-threshold-encryption-mempool.md`, `docs/SCIP/scip-0005-threshold-mempool.md`, `crates/strangecoin-core/src/mempool/encrypted.rs`, `src/mempool/encrypted.rs`, `crates/strangecoin-net/src/protocol/encrypted.rs` |
| **Тест** | `crates/strangecoin-core/tests/encrypted_envelope.rs` (10 + proptest), `tests/encrypted_mempool.rs` (6), `fuzz/encrypted_envelope_decode` (nightly #16, CI-only) |

### V-62 — Bundler Censorship / Centralization (`S5-core-P05`, ADR-0041, SCIP-0006)

| Поле | Значение |
|------|----------|
| **ID** | V-62 |
| **Название** | Цензура / централизация opt-in bundler |
| **STRIDE** | Tampering / Denial of Service / Elevation of Privilege |
| **Описание** | Opt-in bundler (`[aa] bundler_enabled`) решает, какие UserOps попадают в блок; единственный bundler может цензурировать или переупорядочивать спонсируемые операции (fee-based ordering оставляет дискрецию), а злонамеренный валидатор может отбрасывать блоки с чужими bundle. |
| **Stage 5 Mitigation (S5-core-P05)** | **Mitigated (v1, bounded).** Bundler default off (config.toml + restart), детерминированный отбор по effective tip → `user_op_hash`, `MAX_PENDING_USEROPS` + `BUNDLE_MAX_OPS`, `VALIDATE_USER_OP_GAS_LIMIT`, отсутствие фабрикации gas/fees, честные tip-only receipts; `plan_bundle` — чистая функция от пула. UserOp изолирован от plain tx (#32), EntryPoint `0x08` — единственный путь исполнения. |
| **Stage** | S5-core-P05 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+: несколько конкурирующих bundler'ов, inclusion lists (PoS-фаза / Stage 7+), crates, глобальная репутация и slashing. |
| **Monitoring** | Bundle size / drop rate, UserOp pool age, доля rejected-by-validation, отбор по tip |
| **Код** | `src/bundler/mod.rs`, `src/mempool/userop.rs`, `crates/strangecoin-core/src/aa.rs`, `crates/strangecoin-vm-wasm/src/precompiles/entry_point.rs` |
| **Тест** | `tests/account_abstraction.rs::{userop_pool_is_isolated_from_the_transaction_pool,validation_gas_is_bounded_and_bundle_reaches_a_block_receipt}` |

### V-63 — Base Fee Manipulation via Gas Spam (`S5-core-P03`, ADR-0039, SCIP-0003)

| Поле | Значение |
|------|----------|
| **ID** | V-63 |
| **Название** | Манипуляция `base_fee_per_gas` через gas-spam / fee-spiral |
| **STRIDE** | Tampering / Denial of Service |
| **Описание** | Атакующий заполняет блоки выше 50% gas target, чтобы поднять `base_fee` на +1/8 за блок и вытеснить легитимные tx (или, наоборот, подделать `base_fee_per_gas` в заголовке/фее транзакции для получения несуществующего возврата). Резкие скачки fee подрывают предсказуемость `eth_feeHistory`/`agent_estimateTaskCost` и MCP `estimate_fee`. |
| **Stage 5 Mitigation (S5-core-P03)** | **Mitigated (fail-closed, bounded).** `next_base_fee` — чистый ограниченный ±1/8 шаг вокруг 50% target с `base_fee_floor` (из genesis); `validate_block_fees` в `block_executor.rs` отвергает поддельный `base_fee_per_gas` и битые `max_fee`/`max_priority_fee`; `validate_tx_fee_fields` требует `priority <= cap` и `cap >= base`; burn — списание без кредита (уменьшает supply), tip — отдельный coinbase-кредит (#20/#31); `TRANSFER_GAS_COST=21_000` и `BLOCK_GAS_LIMIT` ограничивают объём gas; fee-прогнозы — pure functions (`nearest_rank_percentile`, `FEE_HISTORY_BLOCKS=16`). |
| **Stage** | S5-core-P03 (Stage 5) |
| **Residual Risk** | Низкий/средний (экономический): кратковременный fee-spiral при устойчивом spam не устраняется криптографически; динамическая настройка target/elasticity — ops/SCIP, multidimensional fees (EIP-7706) — Stage 6+ research. |
| **Monitoring** | `base_fee_per_gas` vs floor, gas utilization ratio, reject count by `validate_block_fees`, RBF rate |
| **Код** | `crates/strangecoin-core/src/economics/fee_market.rs`, `crates/strangecoin-core/src/state/inner.rs`, `src/blockchain/block_executor.rs`, `src/api/mod.rs`, `crates/strangecoin-mcp/src/tools/estimate_fee.rs` |
| **Тест** | `tests/eip1559.rs` (tamper→reject, bounded ±1/8, property 1000 блоков, byte-identical fee history), `tests/ui_fee_market.rs`, `tests/mcp_server.rs::mcp_economy_parity_with_eth_and_agent_fee_quote` |

### V-64 — Paymaster Quota / Sponsor Abuse (`S5-core-P06`, ADR-0032; расширение V-48)

| Поле | Значение |
|------|----------|
| **ID** | V-64 (= расширение V-48 на agent sponsor-путь) |
| **Название** | Истощение депозита paymaster / обход квоты `agent_sponsorTx` |
| **STRIDE** | Denial of Service / Elevation of Privilege |
| **Описание** | Агент (или скомпрометированная сессия) затапливает `agent_sponsorTx`, чтобы слить депозит paymaster или обойти per-agent квоту; фабрикованная строка `sponsor_tx` может скрыть злоупотребление; неверный `postOp` расчёт позволяет недоплатить gas. |
| **Stage 5 Mitigation (S5-core-P06)** | **Mitigated (fail-closed, bounded).** Live sponsor RPC: per-session token bucket + per-agent quota (BE-счётчики в meta CF, окно по высоте) + paymaster solvency floor до admission; typed `-32020 QuotaExceeded`, `-32021 PaymasterInsolvent`, `-32022 PolicyDenied`; успешная спонсорская операция порождает реальную индексированную строку `sponsor_tx` (не фабрикация); `postOp` — целочисленный gas-actual settlement в том же блоке; `sponsor_quote` — read-only, квоту не расходует. Решения — чистые функции от session/height/pool state, без wall clock/RNG. |
| **Stage** | S5-core-P06 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+/7: sponsor-signature verification и quota — на admission-слое узла (не полностью on-chain), cross-agent quota sharing / глобальная репутация paymaster и slashing требуют PoS. |
| **Monitoring** | Quota reject rate, paymaster deposit floor, `postOp` over/under-estimate, sponsor_tx row count |
| **Код** | `crates/strangecoin-api/src/{methods.rs,paymaster.rs}`, `src/blockchain/node_paymaster.rs`, `src/storage/paymaster_quota.rs`, `src/faucet/paymaster.rs`, `docs/ADR/0032-stage5-paymaster-design.md` |
| **Тест** | `tests/paymaster.rs` (4), `tests/paymaster_quota.rs` (5), `tests/faucet_paymaster.rs` (4), `tests/account_abstraction.rs::paymaster_solvency_is_checked_before_inclusion`, `tests/mcp_server.rs::mcp_paymaster_quote_is_read_only_and_honest` |

### V-65 — Poisoned Relay / Relay-Subnet Eclipse (`S5-acp-P01`, ADR-0034)

| Поле | Значение |
|------|----------|
| **ID** | V-65 |
| **Название** | Отравленный third-peer ACP relay / relay-subnet eclipse |
| **STRIDE** | Spoofing / Tampering / Denial of Service / Information Disclosure |
| **Описание** | Агент за NAT зависит от сторонних relay-пиров: злонамеренный relay (или eclipse всех relay-capable пиров) может подделать источник, воспроизвести перехваченный конверт, создать циклы/усиление hop, флудить relay-путь, вытесняя другой трафик, или молча удерживать доставку. |
| **Stage 5 Mitigation (S5-acp-P01)** | **Mitigated (v1, bounded).** Inner `AcpEnvelope` проверяется source secp256k1 подписью на каждом hop и никогда не переподписывается; relay только `validate_relay_frame` (без nonce/escrow/settlement), поэтому не может подделать источник или преждевременно settle; outer frame несёт прозрачный `relay_path[]` + `hop_limit`, детекцию дублей `NodeId`, bounded dedup и hard cap до аллокации; origin `NodeId` из аутентифицированной Noise-сессии score-ится за forged/loops/hop abuse (ADR-0022); отдельный `acp_relay` rate bucket; forwarding opt-in (`[acp] relay_enabled` → `Capability::AcpRelay = 0x100`, default off), приём финального хопа — `Capability::AcpRelayRecipient = 0x200` (default on, BF-S5-012 / ADR-0034 Amendment A; без права форвардинга, с тем же source-sig/dedup/bucket/scoring); replay отвергается path-independent nonce-хранилищем финального получателя (#25/#29). |
| **Stage** | S5-acp-P01 (Stage 5) |
| **Residual Risk** | Средний → Stage 6+: доставка best-effort без ack, relay-большинство способно удерживать сообщения (eclipse); multi-path diversity, relay reputation и явный target route — Stage 6+. Inner подпись не связывает path/hop (ограничения только outer frame + peer scoring). |
| **Monitoring** | `AcpRelayViolation` scoring, relay-path depth, dedup hit rate, `acp_relay` bucket pressure, timeout rate |
| **Код** | `docs/ADR/0034-relayed-acp.md`, `crates/strangecoin-net/src/protocol/acp_relay.rs`, `crates/strangecoin-net/src/rate_limiter.rs` |
| **Тест** | `tests/acp_relay.rs` (direct-vs-relay parity + forged/replay/loop/hop/bucket), `cargo test -p strangecoin-net --features acp` |

### V-66 — SCIP Signaling Spam / Fake Activation Pressure (`S5-core-P01`, ADR-0037)

| Поле | Значение |
|------|----------|
| **ID** | V-66 |
| **Название** | Флуд signal-битами / попытка досрочной или откатной активации SCIP |
| **STRIDE** | Tampering / Elevation of Privilege / Denial of Service |
| **Описание** | Майнер/пул выставляет произвольные биты в `BlockHeader.scip_signals`, чтобы симулировать ≥75% поддержку несуществующего SCIP, заблокировать активацию другого SCIP, откатить уже закрытое окно через reorg или подменить activation registry на диске; devnet-override `force_scip_activation` может быть ошибочно применён на mainnet/testnet. |
| **Stage 5 Mitigation (S5-core-P01)** | **Mitigated (fail-closed, monotone).** `scip_signals` hash-committed в каноническом header (FORMAT_VERSION 8); `ActivationRegistry::register` требует `NonMonotonicActivation`/`DuplicateActivation`/`ClosedWindowConflict` fail-closed, `revoke` → `RevocationForbidden`, окна замораживаются (`freeze_window`), `activation_height = (window+1)*2016 + delay`; `passes_threshold` — ≥75% **cumulative work**, а не число блоков; `STAGE5_SCIP_VERSIONS` проверяет порядок версий; `src/storage/scip_registry.rs` — детерминированный BE-кодек с fail-closed на corrupt; `force_scip_activation` — regtest/devnet-only (chain_id=3), persist across restart; `#[cfg]`/config guard на mainnet/testnet. |
| **Stage** | S5-core-P01 (Stage 5) |
| **Residual Risk** | Низкий: при >=75% cumulative work один доминирующий пул легитимно задаёт повестку активации (governance-власть по дизайну ARCHITECT §8); SOC/ops контроль за `force_scip_activation` на production; `docs/SCIP/scip-0003..0007` front matter остаётся Draft/TBD до mainnet freeze. |
| **Monitoring** | `scip_getScipStatus`, signal density по окну, закрытые окна, refusal-счётчики registry, аудит `force_scip_activation` |
| **Код** | `crates/strangecoin-core/src/governance/scip.rs`, `src/governance/mod.rs`, `src/storage/scip_registry.rs`, `src/blockchain/consensus_manager.rs`, `src/cli/scip.rs`, `docs/ADR/0037-scip-signaling-and-activation-registry.md` |
| **Тест** | `tests/scip_signaling.rs` (7: `activations_are_monotone_and_final`, `reorg_through_window_boundary_cannot_change_a_closed_window`, `work_weighted_threshold_is_exact_at_every_count`, `signal_bits_are_committed_to_the_canonical_header`, `devnet_override_is_regtest_only_and_persists_across_restart`, `scip_status_is_byte_identical_and_honest`), `tests/tail_emission.rs`, `tests/staking.rs` |

## Related / unchanged vectors

- **V-48/V-49/V-50** (wire snapshot: eclipse/flood/freshness) — regression; snapshot bootstrap в multi-node agent devnet (`S5-acp-P02`) использует тот же commitment-first verify.
- **V-51/V-52** (witness v2 proof forgery / verify-path gas exhaustion) — regression; stateless witness не покрывает sealed/reveal (честный FBP в V-61).
- **V-53..V-60** (Stage 4 dev-experience: JSON-RPC/WS, MCP session abuse, ACP relay via own node, faucet, indexer, web XSS/CORS, npm supply-chain) — regression; extends: `V-55` → 11 tools / 7 resources + streamable HTTP; `V-56` → third-peer relay (`V-65`).
- **V-MCP-01/02**, **V-ACP-01** — отдельный namespace, не конфликтуют с V-43..V-45 Stage 3.
- **Staking (S5-core-P07 / ADR-0042)**: нового V-id не выделяется — `ValidatorDeposit` ограничен `min 1000 SC / max 5%`, `stake/` namespace защищён от подделки обычными трансферами, SCIP-7 gate на admission/consensus/apply; PoS-векторы (double/surround vote, BLS aggregate abuse, validator-set eclipse) — **Stage 7 residuals**, т.к. ключей, наград и finality в Stage 5 нет.

## Determinism & Honesty (Stage 5)

См. `docs/stage5/INVARIANTS_ENFORCED.md` §Determinism checklist: fee-прогнозы, SCIP signaling, ACP fee_quotes, UserOp/session TTL, faucet ops wall-clock, sealed/relay codecs — pure функции от chain state / инжектируемых height/clock. Ни один инструмент MCP/RPC/UI не фабрикует данные: недоступные поверхности — typed errors / `*_available=false`.

## Residuals

Полный консолидированный список — `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md` (DKG, batch auctions/PBS/multidimensional fees, ZK-ACP ADR-0035, Go/Java/C++ SDK, полная mobile-реализация ADR-0033, TLA+ network/ACP, PoS Stage 7, SCIP-0001 ceremony, BUG-S1-013/015, SCIP-gated carry-over).
