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
