# Stage 5 threat model — S5-core-P05 delta (Account Abstraction)

**Status**: `S5-core-P05` delta only. Baseline `docs/security/THREAT_MODEL.md`
(v4.0); full v5.0 model (V-61..V-66+) lands in `S5-VER-P01`.

## V-62 — bundler censorship / centralization

| Field | Detail |
|-------|--------|
| Threat | An opt-in bundler selects which UserOps enter a block; a single bundler can censor or reorder sponsored operations (fee-based ordering still gives it discretion). |
| Mitigation (v1) | Bundler is opt-in (`[aa] bundler_enabled`, default off, config.toml + restart), deterministic selection by effective tip then `user_op_hash`, `MAX_PENDING_USEROPS` + `BUNDLE_MAX_OPS` caps, no fabricated gas/fees, honest tip-only receipts. Selection is a pure function of pool state; no wall clock/RNG. |
| Residual | Multiple competing bundlers / crates-level anti-censorship lists are Stage 6+; v1 has no slashing. |
| Evidence | `src/bundler/mod.rs`, `src/mempool/userop.rs`, `tests/account_abstraction.rs::userop_pool_is_isolated_from_the_transaction_pool`. |

## Related mitigations (unchanged)

- **V-8/V-10** (frontrunning/sandwich): sealed mempool (P04) unaffected by AA;
  a plain EntryPoint bundle is a public call like any other transaction.
- **V-21** (non-determinism): session-key TTL is a block height, guardian
  signature order is deterministic, all AA RPC outputs are pure chain-state
  reads. `aa::session_key_in_scope` / `aa::social_recovery_approved` are pure.
- **#33 solvency**: insufficient paymaster deposit → typed rejection before
  inclusion; no sponsored operation is executed on an insolvent deposit.
- **V-61** (threshold key holder abuse): unchanged (P04).

## Honest gaps

- Paymaster quota bypass (V-64) is P06 (`ADR-0032`); token paymaster example
  is a v1 stub that fails closed.
- Relay poisoning (V-65) is `S5-acp-P01`; full threat model v5.0 is
  `S5-VER-P01`.
