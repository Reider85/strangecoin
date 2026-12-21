# Stage 5 threat model — S5-core-P05 delta (Account Abstraction)

**Status**: `S5-core-P05` + `S5-acp-P01` deltas. Baseline
`docs/security/THREAT_MODEL.md` (v4.1); full v5.0 model (V-61..V-66+) lands in
`S5-VER-P01`.

## V-62 — bundler censorship / centralization

| Field | Detail |
|-------|--------|
| Threat | An opt-in bundler selects which UserOps enter a block; a single bundler can censor or reorder sponsored operations (fee-based ordering still gives it discretion). |
| Mitigation (v1) | Bundler is opt-in (`[aa] bundler_enabled`, default off, config.toml + restart), deterministic selection by effective tip then `user_op_hash`, `MAX_PENDING_USEROPS` + `BUNDLE_MAX_OPS` caps, no fabricated gas/fees, honest tip-only receipts. Selection is a pure function of pool state; no wall clock/RNG. |
| Residual | Multiple competing bundlers / crates-level anti-censorship lists are Stage 6+; v1 has no slashing. |
| Evidence | `src/bundler/mod.rs`, `src/mempool/userop.rs`, `tests/account_abstraction.rs::userop_pool_is_isolated_from_the_transaction_pool`. |

## V-64 — paymaster quota / sponsor abuse (mitigated in S5-core-P06)

| Field | Detail |
|-------|--------|
| Threat | An agent (or a compromised session) floods `agent_sponsorTx` to drain a paymaster deposit or bypass per-agent quota, and a fabricated `sponsor_tx` row could hide the abuse. |
| Mitigation (S5-core-P06 / ADR-0032) | Live sponsor RPC enforces a per-session token bucket + per-agent quota + paymaster solvency floor before admission; typed `-32020 QuotaExceeded`, `-32021 PaymasterInsolvent`, `-32022 PolicyDenied` rejects. A successful sponsorship emits a real indexed `sponsor_tx` row (no fabricated marker); a genuine `-32601` maps to `NotAvailable` in all three SDKs. All admission decisions are pure functions of session/height/pool state — no wall clock or RNG in encoding paths. |
| Residual | Cross-agent quota sharing and global paymaster reputation are Stage 6+; V-62 bundler censorship remains locally mitigated only. |
| Evidence | `docs/spec/agent_integration.md` §4.3/§5.3/§8, `docs/spec/rpc_api.md` §4 error table, `sdk/python/tests/test_sdk.py` deterministic sponsor mock (locally verified), TS `tests/run.ts` (CI-only, no Node.js on dev host). Live RPC/contract implementation is owned by `src/**` / `crates/strangecoin-api/**`. |

## Related mitigations (unchanged)

- **V-8/V-10** (frontrunning/sandwich): sealed mempool (P04) unaffected by AA;
  a plain EntryPoint bundle is a public call like any other transaction.
- **V-21** (non-determinism): session-key TTL is a block height, guardian
  signature order is deterministic, all AA RPC outputs are pure chain-state
  reads. `aa::session_key_in_scope` / `aa::social_recovery_approved` are pure.
- **#33 solvency**: insufficient paymaster deposit → typed rejection before
  inclusion; no sponsored operation is executed on an insolvent deposit.
- **V-61** (threshold key holder abuse): unchanged (P04).

## V-65 — poisoned relay / relay-subnet eclipse (mitigated in S5-acp-P01)

| Field | Detail |
|-------|--------|
| Threat | An agent behind NAT depends on third-party relay peers to deliver its signed ACP envelopes. A malicious relay (or an eclipse of every relay-capable peer) can forge a source, replay a captured envelope, create path loops/hop amplification, flood the relay path to displace other traffic, or silently withhold delivery so a counterparty never sees the task/settle message. |
| Mitigation (S5-acp-P01 / ADR-0034) | The inner `AcpEnvelope` is verified with the source agent's secp256k1 signature at every hop and never re-signed; relay nodes only validate (no nonce/escrow/settlement), so a poisoned relay cannot fake a source or settle early. The outer frame carries a transparent `relay_path[]` + `hop_limit`, with duplicate-`NodeId` loop detection, bounded dedup and a hard size cap before allocation. The origin `NodeId` from the authenticated Noise session is scored for forged signatures, loops and hop abuse (ADR-0022 ladder). A dedicated `acp_relay` rate bucket prevents relay spam from displacing direct ACP or gossip traffic. Capability + forwarding are opt-in (`[acp] relay_enabled`, default off). Replay is rejected by the final recipient's path-independent `(sender_agent_id, counterparty)` nonce store (invariant #25). |
| Residual | Best-effort delivery has no ack: a relay majority can still withhold messages (eclipse) — multi-path diversity, relay reputation and an explicit target route are Stage 6+. The inner signature does not bind path or hop, so those are enforced only by the outer frame and by peer scoring. |
| Evidence | `docs/ADR/0034-relayed-acp.md`, `crates/strangecoin-net/src/protocol/acp_relay.rs`, `tests/acp_relay.rs` (parity + forged/replay/loop/hop/bucket). |

## Honest gaps

- V-64 is now mitigated (see above), not eliminated: the token-paymaster
  example remains a v1 stub that fails closed, and cross-agent quota/reputation
  is Stage 6+. Full AA/fee UX closeout stays with S5-ui-P02.
- V-65 is mitigated (see above), not eliminated: delivery stays best-effort,
  and a relay-subset eclipse is a Stage 6+ residual. Full threat model v5.0 is
  `S5-VER-P01`.
- TS/browser and console `npm` results are CI-only on this Windows host (no
  Node.js); the Python deterministic mock round-trip was verified locally.

## S5-core-P07 delta (staking placeholder)

- **No new V-id is allocated here**; V-61..V-66+ are reserved for `S5-VER-P01`.
- Deposit abuse surface: min 1000 SC / max 5% of supply are enforced in pure
  core before state mutation; a reserved `stake/` namespace prevents ordinary
  transfers from forging or draining stake accounts; SCIP-7 gates the new tx
  type at admission and consensus. Evidence: core `tests/staking.rs`,
  `tests/staking.rs`.
- PoS-specific vectors (double-vote/surround-vote slashing, BLS aggregate-key
  abuse, validator-set eclipse) are **Stage 7 residuals**, not v5.0 vectors —
  no such keys, rewards or finality exist in Stage 5.
- Honesty: `sc_getValidatorSet` reports `pos_active: false` even after SCIP-7
  activation; depositing is not staking, and no RPC fabricates a validator.
