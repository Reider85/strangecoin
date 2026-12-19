# Stage 5 invariants — S5-core-P05 delta (Account Abstraction)

**Status**: `S5-core-P05` delta only. The full Stage 5 audit (30 baseline +
candidates #31..#35) lands in `S5-VER-P01`; this file records the invariants
added by the AA prompt with concrete evidence so the audit has a stable base.
Baseline: `docs/stage4/INVARIANTS_ENFORCED.md` (30/30).

## Extended invariants

| # | Invariant | Evidence (P05) |
|---|-----------|----------------|
| #20 | fee split is enforced in consensus (EIP-1559 mode) | The EntryPoint bundle is an ordinary `Transaction::Call`, so it goes through `validate_block_fees` / `decompose_fee` unchanged; no AA-specific fee path exists (`src/bundler/mod.rs`, `block_executor.rs`). |

## Candidate invariants added here

| # | Invariant | Evidence |
|---|-----------|----------|
| **#32** | **UserOperation mempool isolation** — UserOps live in a separate pool and execute only through EntryPoint `0x08`; no UserOp ever enters the plain tx pool and no plain tx enters `sc_getUserOpPool`. | `strangecoin_core::mempool::MempoolTrait` (three impls: `src/mempool/traits.rs`), `src/mempool/userop.rs`, `BlockchainFacade::{submit_user_op,user_op_pool_entries}`; `tests/account_abstraction.rs::userop_pool_is_isolated_from_the_transaction_pool`. |
| **#33** | **Paymaster solvency before inclusion** — a sponsored UserOp is rejected unless the recorded paymaster deposit covers its declared gas limit. | `aa::validate_user_op_admission` (`crates/strangecoin-core/src/aa.rs`), `UserOpAdmissionError::Invalid`, `tests/account_abstraction.rs::paymaster_solvency_is_checked_before_inclusion`. S5-core-P06 extends this to the live `agent_sponsorTx` path with a deposit/gas floor plus per-agent quota and per-session rate limit; typed `-32020/-32021/-32022` rejects produce no `sponsor_tx` row (`docs/spec/agent_integration.md` §5.3, SDK mock round-trips in `sdk/python/tests/test_sdk.py`). |

## Regression status

- Baseline 30/30 unchanged; no consensus rule was weakened.
- `agent_signAndSubmitBatch` / `core::batch` untouched: selector stability is
  still pinned in core, and the full `tests/agent_rpc.rs` batch flow remains
  the regression gate.
- Bounded validation gas (`VALIDATE_USER_OP_GAS_LIMIT`) is enforced in the
  pool, the pure EntryPoint router and the VM staticcall seam; evidence in
  `tests/account_abstraction.rs::validation_gas_is_bounded_and_bundle_reaches_a_block_receipt`
  and `crates/strangecoin-vm-wasm/src/precompiles/entry_point.rs`.
- SCIP-6 activation gating (version 5) is regtest-tested with the P01 registry
  override; mainnet/testnet use on-chain signaling only.

## Honest gaps (deferred, not silently omitted)

- Paymaster deposits are a v1 node-side ledger; ADR-0032 (`S5-core-P06`) puts
  the sponsor path on an on-chain contract with an admission floor, but full
  postOp accounting remains a node-side implementation detail owned by
  `src/**` / `crates/strangecoin-api/**` (not locally verified from this doc).
- V-64 (paymaster quota bypass) is mitigated by the live quota/rate/floor
  checks, not eliminated; cross-agent quota sharing is Stage 6+ research.
- The console/SDK closeout here does **not** claim the full AA/fee UX
  (`S5-ui-P02` still owns that); TypeScript `npm test` and browser evidence are
  CI-only on this Windows host (no Node.js).
- Bundler reputation is local/height-based; global slashing is Stage 6+.
- Stage 5 full invariant table + threat model v5.0: `S5-VER-P01`.

## S5-core-P07 delta (staking infrastructure)

- **#19 state root match (regression + extension)**: `ValidatorDeposit` moves an
  amount into the domain-separated `stake/<validator>` account **inside**
  `State.balances`, so the existing SMT root commits to the ledger without a new
  root field or witness version. Evidence:
  `crates/strangecoin-core/tests/staking.rs::deposit_is_committed_by_the_state_root_and_conserves_supply`
  (`root_after` = `compute_state_root`), `tests/staking.rs::validator_deposit_is_gated_and_committed_to_the_state_root`
  (node-committed root = pure-core recompute).
- **Conservation (no rewards/slashing)**: deposit/withdrawal are exact inverses;
  `total_supply` is unchanged and transferred balances are conserved. Evidence:
  core `economics::staking` unit tests, conservation proptest pattern in
  `tests/state_roundtrip.rs`, `tests/staking.rs::pure_core_withdrawal_is_free_and_exact`.
- **#21 / SCIP monotonicity (#35)**: `(7, 6)` is appended to
  `STAGE5_SCIP_VERSIONS`; `ValidatorDeposit` is rejected before activation at
  admission (`state_cache.rs`) and block validation (`block_executor.rs`) plus
  core apply. Evidence: `tests/staking.rs`, `tests/scip_signaling.rs`.
- Honest PoS surface: `sc_getValidatorSet` returns real deposits with
  `pos_active: false`; no validator rotation, rewards, slashing or lock-up is
  active (Stage 7 residual).
