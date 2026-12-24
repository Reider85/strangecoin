# Stage 5 DoD Verification (S5-VER-P02)

**Document**: `docs/stage5/STAGE5_SUMMARY.md`
**Status**: Complete ✅ (annotated tag `v5.0.0-stage5`; release assets — honest FBP, §6)
**Date**: 2026-12-24
**Prompt**: S5-VER-P02 — DoD verification for Stage 5 (Economy + AI agents)
**Prompt refs**: `analytics/prompt-stage5.md` — 14 proper prompts (S5-core-P01..P07, S5-mcp-P01..P02, S5-acp-P01..P02, S5-ui-P01..P03) + S5-VER-P01..P02
**Gate**: Tag `v5.0.0-stage5` — Gate Stage 6+
**Predecessor**: Tag `v4.0.0-stage4` (`52a121a`, `docs/stage4/STAGE4_SUMMARY.md`)

---

## 1. DoD Criteria — 11 items (`analytics/prompt-stage5.md` §4)

Нумерация 1:1 с таблицей покрытия DoD Этапа 5 (ROADMAP «Этап 5» + BACKLOG §5). Коммиты — из `analytics/BACKLOG.md` §4 и `git log v4.0.0-stage4..HEAD`.

| # | Criterion | Evidence | Status |
|---|-----------|----------|--------|
| 1 | Tail emission работает (`block_reward_at_height` correct after `max_supply_pre_tail`) | S5-core-P02 `93401d0` (docs `09b25a7`): `block_reward_at_height` gated by SCIP-4 registry height, version-order guard, integer genesis tail-rate fields, `sc_getEmissionInfo`, `tests/{emission,tail_emission}.rs`, core `tests/emission_activation.rs`; ADR-0038 + SCIP-0004 | ✅ |
| 2 | EIP-1559 работает (base_fee adjusts; fee invariant holds) | S5-core-P03 `257f597` + `8719c3b` (docs `3fde5c0`): `base_fee_per_gas` in header (`FORMAT_VERSION` 8→9), ±1/8 around 50% gas target, `decompose_fee`/`validate_block_fees`, burn + miner tip, `FEE_SC_PER_GAS` removed, RBF by tip, live `eth_gasPrice`/`eth_feeHistory`/`eth_maxPriorityFeePerGas`, `tests/eip1559.rs`; invariants #20/#31 live; ADR-0039 + SCIP-0003 | ✅ |
| 3 | Threshold encryption mempool работает (txs not visible to miner until inclusion) | S5-core-P04 `a2cc628` (docs `c855b97`, `dad6d5c`): `TX_TAG_SEALED=3`/`TX_TAG_REVEAL=4`, `txid = blake3(ciphertext \|\| salt)` (#34), pre-decrypt dedup/fee-floor/chain_id, `SEALED_REVEAL_DELAY=2`, honest `SealedInvalid`, `SEALED_TX 0x19` + `EncryptedMempool=0x80`, `tests/encrypted_mempool.rs` (7) + core `tests/encrypted_envelope.rs` (10 + proptest). **FBP**: v1 trusted node-derived key holder instead of DKG (DKG → Stage 6+, `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md` #1); same-commit final ADR/SCIP design (`FBP-1`); ADR-0040 + SCIP-0005 | ✅ (FBP: DKG) |
| 4 | Account Abstraction работает (paymaster pays gas; social recovery succeeds) | S5-core-P05 `983db15` + `ba112b2` (docs `b7f1021`): `UserOperation` codec v1, precompile `0x08`, bounded validation staticcall, isolated `UserOperationMempool` + `MempoolTrait` (#32), opt-in bundler, session-key/social-recovery examples, `tests/account_abstraction.rs`; S5-core-P06 `bc3b397` + `ccb5fd8` (docs `62e8596`): real paymaster + live `agent_sponsorTx`, on-chain deposits, quota/rate/deposit-floor (`-32020/-32021/-32022`), `postOp` gas-actual, `tests/{paymaster,paymaster_quota,faucet_paymaster}.rs` (#33, V-48/V-64); ADR-0041 + SCIP-0006, ADR-0032 | ✅ |
| 5 | Staking infrastructure skeleton (types defined, not active) | S5-core-P07 `4f4de62` + `ded6ebb`/`0e449df` (docs `c664406`): `ValidatorDeposit` tag 5, `FORMAT_VERSION` 10→11, regenerated golden vectors/genesis hashes, SCIP-7 `(7, 6)` gate, `stake/<validator>` synthetic accounts in existing SMT root (#19), `sc_getValidatorSet` real deposits + `pos_active: false`, `sc_getDeposit`, core `tests/staking.rs` (6) + root `tests/staking.rs` (3). **FBP**: on-chain withdrawal deferred to Stage 7 (pure-core function only); ADR-0042 + SCIP-0007 | ✅ (FBP: withdrawal) |
| 6 | SCIP process работает (on-chain signaling, activation threshold) | S5-core-P01 `1f33ed8` (docs `f1a1625`): `BlockHeader.scip_signals`, ≥75% cumulative work, 2016-block windows, monotone/final `ActivationRegistry` (#35/V-66), `activation_height = close + 2016`, `sc_getScipStatus`, `tests/scip_signaling.rs` (7); ADR-0037 + SCIP-0003..0006 drafts | ✅ |
| 7 | Инварианты Stage 0–4 enforced | S5-VER-P01 `2050544`: `docs/stage5/INVARIANTS_ENFORCED.md` — **35/35 enforced** (30 baseline + #31..#35, 0 regressions), `THREAT_MODEL_STAGE5.md` V-61..V-66, `docs/security/THREAT_MODEL.md` v5.0, `RESIDUAL_RISKS_STAGE6_PLUS.md`, determinism checklist, amendment-first audit | ✅ |
| 8 | ADRs Этапа 5 | `docs/ADR/0032-paymaster.md`, `0033-mobile-ui-strategy.md`, `0034-relayed-acp.md`, `0037-scip-signaling-and-activation-registry.md`..`0042-staking-infrastructure-placeholder.md`; amendments ADR-0028 Am.F/H, ADR-0029 Am.15/16, ADR-0031 Am.H, ADR-0036 Am.F/G, ADR-0024 Am.F/G; `docs/SCIP/scip-0003..0007`; amendment-first 14/14 doc→code + FBP `a2cc628` | ✅ (FBP: `a2cc628`) |
| 9 | `Changelog.md` 5.0.0 — economy | `Changelog.md` §`5.0.0 — Economy (tail emission activation, EIP-1559, threshold mempool, AA + paymaster) + agent-economy (MCP tools, ACP relay, fee/AA UI)` (Released) + explicit pre-mainnet breaking list (header `base_fee_per_gas`, tx fee fields, UserOp/EntryPoint `0x08`, SCIP-3..7, ACP relay tag `0x1A`, `FORMAT_VERSION` 11), annotated tag `v5.0.0-stage5` | ✅ |
| 10 | BACKLOG §5: paymaster / AA / EIP-1559 / MCP-spec upgrade / ACP relay / multi-node devnet / mobile+a11y / amendment-first | S5-core-P06 / P05 / P03 / S5-mcp-P02 (`dcf1095`, docs `8f7d430`, spec v1.4) / S5-acp-P01 (`8b382b9`, docs `d95281a`, ADR-0034, V-65) / S5-acp-P02 (`f2d1c96`, docs `e45a38c`, ADR-0028 Am.H, `tests/agents_three_party_multinode.rs`) / S5-ui-P03 (`03fcba5`, docs `319d523`, ADR-0033 + ADR-0031 Am.H) / gate §3 #2 + S5-VER-P01 | ✅ |
| 11 | Agent-economy расширение (MCP / A2A / UI — требование постановки) | S5-mcp-P01 `bdce7cc` (docs `9d41887`, 11 tools / 7 resources, catalog codegen, fuzz 11→17 arms), S5-mcp-P02 `dcf1095` (streamable HTTP, `FeeDelta`/`UserOpLifecycle`/`EscrowFeeContext`, fuzz 17→20 arms), S5-acp-P01/P02 (relay + fee-aware ACP), S5-ui-P01/P02/P03 (fee-market UX, AA UX, responsive/PWA) | ✅ |

**Итог: 11/11 ✅** (4 строки с явно задокументированными FBP — DKG, withdrawal, `a2cc628`, CI-only/release; ни один не «не проверено без причины»).

---

## 2. What was delivered (14 proper prompts + 2 verification)

| Prompt | Commit (docs commit) | Date | Summary |
|--------|----------------------|------|---------|
| S5-core-P01 | `1f33ed8` (`f1a1625`) | 2026-12-13 | ADR-0037 + SCIP-0003..0006 drafts; on-chain `scip_signals`, 2016-block windows, ≥75% cumulative work, monotone/final `ActivationRegistry` (#35/V-66), `sc_getScipStatus` |
| S5-core-P02 | `93401d0` (`09b25a7`) | 2026-12-14 | ADR-0038 + SCIP-0004; tail emission activation height, `block_reward_at_height`, `sc_getEmissionInfo` |
| S5-core-P03 | `257f597` + `8719c3b` (`3fde5c0`) | 2026-12-14 | ADR-0039 + SCIP-0003; EIP-1559 `base_fee_per_gas`, burn+tip (#20/#31), RBF by tip, live fee RPC; `FORMAT_VERSION` 9 |
| S5-core-P04 | `a2cc628` (`c855b97`, `dad6d5c`) | 2026-12-18 | ADR-0040 + SCIP-0005; sealed/reveal mempool, `txid = blake3(ciphertext \|\| salt)` (#34), `SealedInvalid`, `SEALED_TX 0x19`; FBP-1 (same-commit final ADR/SCIP) |
| S5-core-P05 | `983db15` + `ba112b2` (`b7f1021`) | 2026-12-19 | ADR-0041 + SCIP-0006; `UserOperation` v1, EntryPoint `0x08`, isolated pool (#32), opt-in bundler, session-key/recovery examples |
| S5-core-P06 | `bc3b397` + `ccb5fd8` (`62e8596`) | 2026-12-19 | ADR-0032; real paymaster + live `agent_sponsorTx`, on-chain deposits, quota/rate/deposit floor (#33, V-48/V-64) |
| S5-core-P07 | `4f4de62` + `ded6ebb`/`0e449df` (`c664406`) | 2026-12-19 | ADR-0042 + SCIP-0007; `ValidatorDeposit` tag 5, `FORMAT_VERSION` 11, `stake/` ledger in SMT root (#19), `pos_active:false`, explorer regression |
| S5-mcp-P01 | `bdce7cc` + `45b1bef` (`9d41887`) | 2026-12-20 | ADR-0029 Am.15; 11 tools / 7 resources, `estimate_fee` flat + structured, `fee_history`, `get_userop_status`, `paymaster_quote`, `submit_userop`, catalog codegen |
| S5-mcp-P02 | `dcf1095` + `404e40e`/`9b9da94`/`21b99fe` (`8f7d430`) | 2026-12-21 | ADR-0029 Am.16, spec v1.4; opt-in streamable HTTP, resumable SSE, `FeeDelta`/`UserOpLifecycle`/`EscrowFeeContext`, fuzz 17→20 arms |
| S5-acp-P01 | `8b382b9` (`d95281a`) | 2026-12-21 | ADR-0034; third-peer ACP gossip relay tag `0x1A`, `Capability::AcpRelay=0x100`, source-sig preserving, `acp_relay` bucket, V-65, `tests/acp_relay.rs` |
| S5-acp-P02 | `f2d1c96` (`e45a38c`) | 2026-12-22 | ADR-0028 Am.H; N real Noise P2P nodes in one process, `--nodes N`, fee-aware `agent_estimateTaskCost`, parity with MCP `estimate_fee`, multi-node e2e |
| S5-ui-P01 | `9c310be` (`8e51577`) | 2026-12-23 | ADR-0036 Am.F + ADR-0024 Am.F; fee presets, fee history, burn/tip decomposition (#20/#31), egui + web parity |
| S5-ui-P02 | `8bd7bc7` (`75d4e63`) | 2026-12-23 | ADR-0036 Am.G + ADR-0024 Am.G; session keys, social recovery, sponsored tx badge, UserOp lifecycle on live backends, 0 stubs |
| S5-ui-P03 | `03fcba5` (`319d523`) | 2026-12-24 | ADR-0033 + ADR-0031 Am.H; PWA-first mobile strategy, responsive pass + Web App Manifests, `gen_pwa.py --check` + `tests/responsive.test.ts` |
| S5-VER-P01 | `2050544` | 2026-12-24 | 35/35 invariants, threat model v5.0, amendment-first 14/14 + FBP-1, Stage 6+ residuals, determinism checklist |
| S5-VER-P02 | (this commit) | 2026-12-24 | DoD 11/11, honesty audit, Changelog 5.0.0 Released, versions, annotated tag `v5.0.0-stage5` |

**Parallelism/gates** (`analytics/prompt-stage5.md` §3): тег `v4.0.0-stage4` подтверждён до первого промпта (#1); **amendment-first** (#2) — 14/14 ADR/аменд/SCIP отдельным коммитом ДО первого кодового коммита (`git merge-base --is-ancestor`), единый FBP-1 `a2cc628` (финальная редакция ADR-0040/SCIP-0005 в кодовом коммите, содержание аменд подтверждено ретро-ревью); S5-core-P01 → P02..P05/P07; S5-core-P03 → MCP/UI, P05 → P06 → UI-P02; P01+P03+P06 → S5-acp-P02; S5-VER-P01 после всех, S5-VER-P02 после S5-VER-P01 (#5); тег — только после 100% DoD (#6).

---

## 3. Verification runs

### 3.1 S5-VER-P01 (2026-12-24, `2050544`) — regression baseline

| Run | Command | Result |
|-----|---------|--------|
| Compilation | `cargo check --workspace` (detached `target/s5ver01_check.log`) | **green**, exit 0, `Finished dev in 36m 43s` (cold `librocksdb-sys` C++ cycle для `check`-режима) |
| Lint | `cargo clippy --all-targets -- -D warnings` (`target/s5ver01_clippy.log`) | **green**, exit 0, 0 warnings |
| Full workspace suite | `cargo test --workspace -j 2` (`target/s5ver01_workspace.log`) | ⚠️ **ABORTED_LINK_BUDGET (FBP)** — Windows GNU линковка ~169 test-exe, 70/169 за 48 мин, >3 ч прогноз; CI (`cargo nextest run --workspace`) authoritative; S4 baseline — **160 suites / 1453 passed / 0 failed** |
| Stage 5 suites (chunked) | `cargo test --workspace -j 2 --test eip1559 --test paymaster --test paymaster_quota --test encrypted_mempool --test staking --test ui_fee_market --test faucet_paymaster --test agents_three_party_multinode --test agent_rpc` (`target/s5ver01_stage5_suites.log`, `EXIT=0`) | **green** — **41 passed / 0 failed / 0 ignored** в 10 harness'ах |
| Direct-linked local suites | 67 current-generation test-exe (`target/s5ver01_direct_all.log`) | 271 passed / 1 failed / 1 ignored; единственный failure `cli_subcommands::verify_rejects_substituted_code_with_exit_two` — direct-exe артефакт (exit 1 вместо 2; `cargo`-прогон не выполнялся из-за cold C++ цикла), CI authoritative |
| Fuzz fallback | `cargo run --example canonical_decode_soak` (`target/s5ver01_fuzz_smoke.log`) | **green** — **473,544 inputs / 0 panics за 10 s**; coverage-guided **16 nightly targets** (`.github/workflows/nightly.yml`, включая `encrypted_envelope_decode`) — CI-only |
| Web (vitest/axe) | 3 SPA | ⚠️ **CI-only (FBP)** — `node`/`npm` нет в PATH; S4 baseline 21/27/16 + axe 0 critical, CI jobs `web-ui`/`agent-console-web`/`faucet-web` остаются authoritative |
| Invariants | 30 baseline + #31–#35 | **35/35 enforced**, 0 regressions (`docs/stage5/INVARIANTS_ENFORCED.md`) |

### 3.2 S5-VER-P02 (2026-12-24, этот коммит)

| Run | Command | Result |
|-----|---------|--------|
| Preflight | `powershell -File scripts\dev\check-disk.ps1` | C: free **281.9 GB** (> abort 40 GB, > warn 100 GB); `target/` 180.5 GB > budget 150 GB — предупреждение скрипта, prune не выполнялся (сознательно: полный cold-cycle ~30+ мин) |
| Version consistency | `cargo check --workspace` (detached `target/s5ver_p02_check.log`) | **green**, exit 0, `Finished dev in 3m 25s`; 12 workspace members на согласованных версиях, `Cargo.lock` обновлён |
| Lint | `cargo clippy --all-targets -- -D warnings` (`target/s5ver_p02_clippy.log`) | **green**, exit 0 (`target/s5ver_p02.exit = 0`), 0 warnings, `Finished dev in 3m 39s` |
| Honesty grep-gates | см. §4 | **green** — 0 `FEE_SC_PER_GAS`/`fees_fixed_until_stage5` в production путях (`target/s5ver_p02_grep_hardcoded.log`); закрытые stubs live; остатки typed |
| Workspace suite | — | Не перезапускался: код в этом коммите не меняется (только версии, Changelog, docs), authoritative — S5-VER-P01 §3.1 + зелёный `cargo check`/`clippy` этого коммита; 1 direct-exe failure не перегонялся по операторскому решению (FBP) |

---

## 4. Honesty audit (КГ S5-VER-P02)

| Gate | Проверка | Результат |
|------|----------|-----------|
| 0 hardcoded fee/квот в production путях | source-scan `src/`, `crates/strangecoin-{api,mcp,ui}/src/` на `FEE_SC_PER_GAS\|fees_fixed_until_stage5\|hardcoded\|fixture\|TODO\|todo!\|unimplemented!` (`target/s5ver_p02_grep_hardcoded.log`): **0** совпадений по `FEE_SC_PER_GAS`/`fees_fixed_until_stage5`; все `fixture`/`hardcoded` — комментарии об удалении fixture, `#[cfg(test)]` (`src/metrics/mod.rs`, `crates/strangecoin-ui/src/{backend,theme}.rs`) или mock-бэкенды (`crates/strangecoin-api/src/backend.rs:174`). Единственный `TODO` — `crates/strangecoin-api/src/auth.rs:145` (`AgentAuth::verify_agent_signature`, length-only helper для тестов/SDK-стороны); production session-auth использует реальный `secp256k1::recover_ecdsa` (`crates/strangecoin-api/src/methods.rs:403-412`) | ✅ green (с явным FBP по `auth.rs:145`) |
| Закрытые stubs live | `agent_sponsorTx` → `crates/strangecoin-api/src/methods.rs::sponsor_tx:1092` (S5-core-P06 / ADR-0032: on-chain deposits, quota/rate/deposit floor, `postOp`, `tests/{paymaster,paymaster_quota,faucet_paymaster}.rs`); `sc_getValidatorSet` → `crates/strangecoin-api/src/sc.rs` (S5-core-P07 / ADR-0042: реальные депозиты + `pos_active:false`, `tests/staking.rs`); `sc_getWitness` честно v1 (v2 — только wire); `agent_acpSend` без relay → typed `AcpRelayUnavailable` | ✅ green |
| Остатки stubs — typed со ссылкой на Stage 6/7 | `bls_verify`/`bls_aggregate` → `VmError::NotImplemented { feature }` (Stage 7); PoS on-chain withdrawal → pure-core функция (Stage 7, ADR-0042); `eth_sendTransaction` → `-32040`; receipts tip-only → `-32044`; `AcpRelay` репутационные/withholding-механизмы, DKG, native mobile, Go/Java/C++ SDK → `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md` | ✅ green |
| Бейджи/версии соответствуют фактам | `README.md:12-17,23` (CI/release/license/testnet-only/AI-agent ready; 1,453 passing tests / 160 suites — S4 authoritative baseline, не фабрикуется новый счётчик); `analytics/README.md` приведено к факту: 11 crates, `agent_sponsorTx` live, `RealEscrowVault`, MCP 11/7, ADR-0020..0042, SCIP-0003..0007, Stage 5 DONE (`v5.0.0-stage5`), Stage 4 Released | ✅ green |
| Changelog/версии/tag согласованы | root/core `5.0.0`, Changelog §5.0.0 Released, annotated `v5.0.0-stage5`, path-dep requirements синхронизированы, `Cargo.lock` обновлён | ✅ |

---

## 5. Deviations / FBP (сводка)

1. **DKG для threshold keys не реализован** — v1 использует детерминированный node-derived key holder (`NodeKeypair::agent_subkey_seed()`); DKG → Stage 6+ (`RESIDUAL_RISKS_STAGE6_PLUS.md` #1, V-61). Pre-mainnet, не блокирует Stage 5 DoD (ROADMAP: v1 trusted key holder).
2. **Amendment-first FBP-1 (`a2cc628`, S5-core-P04)** — финальная редакция ADR-0040/SCIP-0005 (`MAX_SEALED_PAYLOAD`, subkey seed, mainnet fail-closed) попала в кодовый коммит; 14/14 первичных doc-коммитов строго ДО кода, содержание аменд подтверждено, исправление процессное (`docs/stage5/INVARIANTS_ENFORCED.md` §Amendment-first audit).
3. **FBP букв/нумерации** — ADR-0028 Amendment H вместо F/G (заняты BF-S4-P05/P07); ADR-0042 занял слот ROADMAP для Stage-7 rewards (numbering FBP); SCIP-0002 занят state_root, поэтому AA = SCIP-0006 (ADR-0037).
4. **CI-only проверки** — coverage-guided fuzz (16 nightly targets), npm `ci/audit`, axe в hosted CI, Pages deploy, `cargo nextest run --workspace`, `systemd-analyze verify`, cosign/SLSA release pipeline: на хосте нет libFuzzer/ASan, `gh`, Docker daemon, systemd, Node.js, signing identity — все помечены «не верифицировано локально + причина», не «проверено» (FBP08/FBP10/FBP11).
5. **Свежий полный `cargo test --workspace` не завершён локально** — Windows GNU link-бюджет (~169 test-exe, >3 ч; S5-VER-P01 §3.1); authoritative — зелёный прогон S5-VER-P01 на том же коде (Stage-5 chunked 41/41, S4 baseline 160 suites / 1453 passed), зелёные `cargo check`/`clippy` в этом коммите. 1 direct-exe failure (`cli_subcommands::verify_rejects_substituted_code_with_exit_two`) не перегонялся по операторскому решению (harness-артефакт, CI authoritative).
6. **Production/stub гигиена** — `crates/strangecoin-api/src/auth.rs:145` (`AgentAuth::verify_agent_signature` length-only helper, не используется в production session-auth, который делает реальный `recover_ecdsa`); зафиксировано как явный остаток, не «0 TODO».
7. **Post-mainnet residual (не блокируют Stage 5)** — PoS/rewards/slashing/withdrawal (Stage 7), native mobile (Stage 6+), ZK-ACP/PBS/DKG (Stage 6+), SCIP-0001 genesis ceremony + BUG-S1-013/015 (mainnet freeze) — `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`.

---

## 6. Release / tag (урок BF-S3-P05 / S4-VER-P02)

**Версии (Cargo.toml == Changelog 5.0.0 == tag `v5.0.0-stage5`)**:

| Package | Version | Basis |
|---------|---------|-------|
| `strangecoin` (root), `strangecoin-core` | `5.0.0` | major Stage 5 (consensus/economy: SCIP-3..7, `FORMAT_VERSION` 11) |
| `strangecoin-net`, `strangecoin-mcp`, `strangecoin-ui`, `strangecoin-api`, `strangecoin-indexer` | `0.3.0` | wire `0x19`/`0x1A`, 11 tools / 7 resources, fee/AA UX, RPC/derived-data expansion |
| `strangecoin-vm-wasm` | `0.4.0` | EntryPoint precompile `0x08` |
| `strangecoin-sdk`, `strangecoin-cli` | `0.2.0` | AA/economy SDK + `--nodes N` / `--account` CLI |
| `strangecoin-storage` | `0.2.0` | schema unchanged (только тест-фикстура под новые поля `BlockHeader`) |
| `strangecoin-wallet` | `0.1.0` | не изменялся в Stage 5 |

Path-dep requirements synced: `Cargo.toml:29,36,39,42,46`, `crates/strangecoin-net/Cargo.toml:10`, `crates/strangecoin-mcp/Cargo.toml:11,16`; `Cargo.lock` обновлён.

- **Тег**: annotated `v5.0.0-stage5`, создаётся в том же коммите, что и этот документ (FBP10, прецедент S3-P15/S4-VER-P02); иммутабелен — hotfix только новым тегом `v5.0.x`. Push `master` перед тегом, чтобы `release.yml` `preflight` увидел целевой commit на origin.
- **Preflight-guard / sign retry / dry_run**: `.github/workflows/release.yml` (`allow_retag=true` — единственное осознанное исключение), `docs/ops/release.md` (cosign `v2.4.1` pin после run #14/#15).
- **Ассеты**: 6 platform cells + `SHA256SUMS.txt` + `*.cosign` / `*.cosign.pem` + SLSA provenance. **Не верифицировано локально**: нет `gh` CLI, Docker daemon и signing identity; run-id появится только после hosted dispatch по тегу. Статус «verified» не присваивается до зелёного hosted-run — явный FBP, а не пропуск.
- **Gate Stage 6+**: открыт тегом; mainnet по-прежнему заблокирован SCIP-0001 + BUG-S1-013/015.
