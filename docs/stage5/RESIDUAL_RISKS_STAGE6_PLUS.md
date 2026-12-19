# Stage 6+ residuals — S5-core-P05 (Account Abstraction)

**Status**: delta from `S5-core-P05`. Full consolidated list lands in
`S5-VER-P01`. Baseline: `docs/stage4/RESIDUAL_RISKS_STAGE5_PLUS.md` and
`docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md`.

1. **Bundler decentralization / anti-censorship** (V-62): v1 is opt-in with
   deterministic selection; multiple bundlers, inclusion lists and crates are
   Stage 6+ (inclusion lists are PoS-phase / Stage 7+ in ROADMAP).
2. **Global bundler/paymaster reputation and slashing**: v1 is local,
   height-based and bounded by pool caps; slashing requires PoS (Stage 7).
3. **On-chain paymaster + postOp accounting**: ADR-0032 / `S5-core-P06`
   delivers the live sponsor RPC (`agent_sponsorTx` and the three helper
   methods) with quota/rate/solvency-floor admission, typed
   `-32020/-32021/-32022` errors and indexed `sponsor_tx` activity rows.
   Residual: the WASM paymaster enforces deposit/withdraw and signature-checked
   withdrawal on-chain, while sponsor-signature verification and quota are
   enforced at admission (`src/**`, `crates/strangecoin-api/**`); global
   cross-agent quota/reputation and slashing remain Stage 6+/7 work. Full
   AA/fee UX is S5-ui-P02.
4. **Session-key / social-recovery policy sophistication**: the examples
   enforce a height TTL + selector scope and a guardian threshold over
   pre-verified approvals; arbitrary validator modules and key rotation are
   left to user contracts (no protocol change).
5. **Receipt index for UserOps**: ADR-0024 has no receipts CF, so
   `eth_getUserOperationReceipt` is tip-only; a persisted receipt index is a
   storage implementation detail deferred to a later stage.
6. **`FORMAT_VERSION` / genesis**: the UserOp codec is versioned independently
   (v1); if a future AA change must enter header/tx encoding, the shared
   `FORMAT_VERSION` bump + genesis regeneration is required.
7. **Stage 5 full audit**: candidate #31 (fee), #34 (sealed commitment),
   #35 (SCIP monotonicity) and threat model v5.0 — `S5-VER-P01`.
8. **Staking placeholder (S5-core-P07 / ADR-0042)**: deposits are recorded and
   state-root-committed, but **no** validator set activation, Casper FFG finality,
   BLS12-381 aggregate keys, rewards, slashing, lock-up or withdrawal lock
   exists. Withdrawal is a pure-core function in v1; an on-chain withdrawal
   transaction/RPC is deferred to Stage 7 (explicit FBP in ADR-0042). Global
   slashing requires PoS (Stage 7); `sc_getValidatorSet` reports real deposits
   with `pos_active: false` and never claims a live validator set.
