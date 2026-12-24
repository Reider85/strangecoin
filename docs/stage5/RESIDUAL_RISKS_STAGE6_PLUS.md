# Stage 6+ Residual Risks (S5-VER-P01 consolidated)

**Document**: `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`
**Status**: Complete — consolidated audit S5-VER-P01 (2026-12-24)
**Prompt**: `analytics/prompt-stage5.md:592`
**Baseline**: `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` (S4-VER-P01, 37 rows), `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`, `analytics/BACKLOG.md` §5/§6, `analytics/prompt-stage5.md` §5
**Supersedes**: incremental `S5-core-P05` / `S5-core-P07` / `S5-ui-P03` deltas in this file.

## 1. Stage 5 → Stage 6+ residuals (authoritative list)

| # | Residual | Stage | Reason / current v1 state | ADR/SCIP |
|---|----------|-------|---------------------------|----------|
| 1 | **DKG (distributed key generation) для threshold keys** (V-61) | 6+ | v1 sealed mempool использует один доверенный key holder (`NodeKeypair::agent_subkey_seed()`); при компрометации node seed возможна ранняя расшифровка и frontrunning (V-8/V-10). PoW без slashing — только потеря fee; stateless witness не покрывает sealed/reveal | ADR-0040, SCIP-0005 |
| 2 | **Batch auctions / PBS / multidimensional fees (EIP-7706)** | 6+ research | ROADMAP: research, не реализация; текущий fee market — odimensional EIP-1559 ±1/8, opt-in bundler с детерминированным отбором | ADR-0039, SCIP-0003 |
| 3 | **Bundler decentralization / anti-censorship** (V-62) | 6+ / 7 | v1 opt-in (`[aa] bundler_enabled`, default off), локальная height-based репутация; несколько конкурирующих bundler'ов, inclusion lists (PoS-фаза), crates, глобальный slashing — отсутствуют | ADR-0041, SCIP-0006 |
| 4 | **Global paymaster / bundler reputation, on-chain postOp, cross-agent quota** (V-64) | 6+ / 7 | Sponsor-signature verification и quota enforcement живут на admission-слое узла (`src/**`, `crates/strangecoin-api/**`), postOp — node-side v1 ledger; глобальная репутация и slashing требуют PoS | ADR-0032 |
| 5 | **Relay-majority withholding / relay reputation / explicit target route** (V-65) | 6+ | ACP relay — best-effort доставка без ack; source-sig проверяется на каждом hop, path/hop/dedup + `acp_relay` bucket ограничивают флуд, но relay-большинство способно удерживать сообщения (eclipse). Multi-path diversity и репутация — Stage 6+ | ADR-0034 |
| 6 | **ZK-proofs для ACP escrow** | 6+ research | BACKLOG §5; v1 — on-chain txid + receipt-checked `RealEscrowVault` settlement | ADR-0035 |
| 7 | **Go / Java / C++ SDK** | 5+ → 6+ | Нет ADR; capacity после тега (Rust + TS/Python SDK доступны); FBP в S5-VER-P02 | — |
| 8 | **Полная mobile-реализация (native wrapper, offline keystore, push, offline cache, real-device layout/touch)** | 6+ после ADR-0033 | Stage 5 зафиксировал PWA-first стратегию + responsive/PWA manifests на трёх SPA, `gen_pwa.py --check` + `tests/responsive.test.ts`; критерии перехода к native — ADR-0033 §Decision.3; «mobile app soon» не обещается | ADR-0033 |
| 9 | **egui native accessibility maturity (AccessKit widget metadata + real-AT CI)** | 6+ | `eframe`/`egui =0.30.0` уже включает `accesskit` default-on, но виджеты `crates/strangecoin-ui` не заполняют AccessKit labels/roles из Fluent-каталогов; VoiceOver/NVDA/TalkBack e2e не верифицировано. Pure-Rust WCAG AA hard gate остаётся авторитетным | ADR-0031 Amendment H |
| 10 | **TLA+ полное model-checking network/ACP spec, внешний аудит** | 6 | `docs/spec/consensus.tla` — только консенсус (35,207 состояний PASS, 10 инвариантов); network protocol и ACP formal spec → TLA+ в Stage 6; external security audit — там же | — |
| 11 | **PoS migration: Casper FFG / BLS12-381 / slashing / validator rotation / rewards / lock-up / on-chain withdrawal** | 7 | Stage 5 поставляет только skeleton: `ValidatorDeposit` tag 5, `FORMAT_VERSION` 11, `stake/` synthetic accounts в существующем SMT root (#19), min 1000 SC / max 5%, SCIP-7 gate, `sc_getValidatorSet` с `pos_active:false`. Withdrawal v1 — pure-core функция (on-chain tx/RPC отложен, FBP ADR-0042) | ADR-0003, ADR-0042, SCIP-0007 |
| 12 | **SCIP-0001 genesis ceremony + BUG-S1-013 / BUG-S1-015 ops-gates** | mainnet freeze | Human ops (air-gapped keygen, замена burned genesis key); НЕ блокируют Stage 5; единственный блокер mainnet вместе с DKG/ops | SCIP-0001, `docs/stage0/CRITICAL_ISSUES_CLOSED.md` |
| 13 | **STATE/consensus carry-over (SCIP-gated)** | SCIP-gated | Verkle/KZG замена SMT (ADR-0006), state expiry (ADR-0025), receipts prune / contract storage prune, state rent / global state cap, Erlay full minisketch (`impl_id=1`, ADR-0021), constructor gas burning, peer scoring weights / seed rotation / TOFU (ops) | ADR-0006/0021/0025 |
| 14 | **Execution / infra carry-over** | 6+ | Block-STM parallel execution, K-framework / ZK-VM, persistent SMT (trie-узлы в DB), deep-history witness build (`O(height)`), snapshot withholding / multi-peer quorum (V-44/V-48/V-50), JSON-RPC public port auth/TLS (reverse-proxy), WS adaptive limits, faucet WAF/key rotation, web axe в реальном браузере (jsdom `color-contrast` off), npm supply-chain CI-only | ADR-0024, ADR-0036 |
| 15 | **ACP lifecycle indexer projections не ревертируются на reorg** | 6+ (derived UI) | `node_side acp/lifecycle/` + проекции indexer keyed by task; FBP ADR-0024 Amendment C; не consensus state | ADR-0024 Am.C |
| 16 | **Indexer v1 БД не мигрируется** | ops | `INDEXER_FORMAT_VERSION=2` fail-closed → regenerate, не migration | ADR-0024 Am.B |
| 17 | **UserOp receipts index / tip-only `eth_getUserOperationReceipt`** | 6+ | В storage нет receipts CF; persisted receipt index — implementation detail | ADR-0024, ADR-0041 |
| 18 | **WIT / Wasm Component Model ABI migration** | 5+ / 6+ | JSON ABI остаётся MVP; format_version placeholder | ADR-0013 |

## 2. Сверка с `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` (37 строк)

### 2.1 Closed в Stage 5

| Исходная строка | Закрывающий промпт / evidence |
|-----------------|-------------------------------|
| §1 L21 Paymaster / AA / social recovery (V-23) | `S5-core-P05` (ADR-0041, SCIP-0006: UserOp v1, `0x08`, isolated pool, opt-in bundler, session-key/recovery examples), `S5-core-P06` (ADR-0032, live `agent_sponsorTx`, V-64), `S5-ui-P02` (AA UX) |
| §1 L22 EIP-1559 dynamic base fee / fee split (#20) | `S5-core-P03` (ADR-0039, SCIP-0003: `base_fee_per_gas`, burn+tip, `FEE_SC_PER_GAS` удалён, #20/#31 live) |
| §1 L27 ACP-over-gossip relay | `S5-acp-P01` (ADR-0034, V-65: tag `0x1A`, `Capability::AcpRelay=0x100`, source-sig preserving, path/hop/dedup, `acp_relay` bucket, `tests/acp_relay.rs`) |
| §3 L55 Fee market / #20 (половина fee market) | `S5-core-P03`; **constructor gas burning** остаётся в §1 #13 |
| §5 L105 Threshold encryption mempool (MEV) | **v1 closed** `S5-core-P04` (ADR-0040, SCIP-0005, V-61, #34); DKG → §1 #1 |
| §5 L108 Multi-node P2P agent devnet | `S5-acp-P02` (ADR-0028 Amendment H, `tests/agents_three_party_multinode.rs`) |
| §5 L110 Amendment-first gate | Гейт §3 #2: 14/14 doc→code + FBP `a2cc628`, таблица в `docs/stage5/INVARIANTS_ENFORCED.md` |

### 2.2 Частично закрыты (остаток — §1)

| Исходная строка | Статус после Stage 5 |
|-----------------|----------------------|
| §1 L23 Threshold encryption (V-08/V-10) | sealed/reveal v1 live; DKG → §1 #1 |
| §1 L25 Mobile UI | PWA-first strategy + responsive spike (`S5-ui-P03`, ADR-0033); native impl → §1 #8 |
| §1 L29 MCP spec upgrade | opt-in 2025-03-26 streamable HTTP (`S5-mcp-P02`, ADR-0029 Am.16); OAuth 2.1 / полный spec parity → Stage 6+ |
| §2 L41 MCP write-tool session TTL/revocation | `submit_userop` session-gated, streamable HTTP наследует Ed25519 + `SessionAuthorizer` + bounded history; глобальные per-IP HTTP лимиты/revocation → ops/Stage 6+ |

### 2.3 Остаются открытыми (без изменений)

- §1 L24 batch auctions / inclusion lists → §1 #2/#3; §1 L26 Go/Java/C++ SDK → §1 #7; §1 L28 ZK-ACP → §1 #6; §1 L30 WIT Component Model → §1 #18; §1 L31 Verkle/state expiry/receipts prune/state rent → §1 #13.
- §2 L37 ACP lifecycle indexer reorg → §1 #15; L38 indexer v1 DB → §1 #16; L39 JSON-RPC public port auth/TLS → §1 #14; L40 WS adaptive limits → §1 #14; L42 faucet draining/hot-wallet ops → §1 #14; L43 web axe/CORS/XSS real-browser → §1 #14; L44 npm supply-chain → §1 #14; L45 ops-packaging / release assets → S5-VER-P02.
- §3 L51..L54, L56, L57; §4 L63..L72 → §1 #10/#11/#12/#13/#14 (включая `sc_getValidatorSet` `pos_active:false`, PoS Stage 7, SCIP-0001 ceremony, BUG-S1-013/015).

## 3. Honesty note

Ни один residual не фабрикуется как «решённый»: там, где Stage 5 закрыл только стратегию или v1 с доверенным компонентом (DKG, mobile native, relay-withholding, admission-side paymaster), это явно помечено в §1 и в `docs/stage5/THREAT_MODEL_STAGE5.md`. CI-only прогоны (fuzz nightly 16 targets, web vitest/axe, Pages/release dispatch) на Windows-хосте не верифицируются локально — см. `docs/stage5/INVARIANTS_ENFORCED.md` §Regression Audit Results.
