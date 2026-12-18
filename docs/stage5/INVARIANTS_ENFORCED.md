# Stage 5 Invariants Enforced — S5-core-P04 delta (sealed mempool)

**Document**: `docs/stage5/INVARIANTS_ENFORCED.md`
**Status**: S5-core-P04 delta complete; full Stage 5 audit (30 baseline + #31..#36) lands in `S5-VER-P01`
**Prompt**: `analytics/prompt-stage5.md` §S5-core-P04 (ADR-0040 + Amendments A/B, SCIP-0005)
**Baseline**: `docs/stage4/INVARIANTS_ENFORCED.md` (30/30 on `v4.0.0-stage4`)

## Extended invariant

| # | Invariant | Stage 5 (S5-core-P04) enforcement | Evidence |
|---|-----------|-----------------------------------|----------|
| **#12** | `txid = commitment over canonical transaction bytes` | Extended to the ciphertext path: `sealed_txid = blake3(ciphertext \|\| salt)` (no domain separator — exact ADR-0040 §2 formula). `Transaction::Sealed::txid()` and the core codec use the same function; receipts, O(1) txid index, mempool dedup and gossip dedup all key by the sealed commitment. Plaintext txid is not derivable from the envelope. | `crates/strangecoin-core/src/mempool/encrypted.rs::sealed_txid`, `crates/strangecoin-core/tests/sealed_reveal.rs::sealed_commitment_is_over_ciphertext_and_salt`, `tests/sealed_mempool.rs::replay_and_salt_reuse_are_rejected_and_bad_ciphertext_is_honest` |

## Candidate invariant #36 (Stage 5, S5-VER-P01 candidate)

| # | Candidate | Meaning | Evidence |
|---|-----------|---------|----------|
| **#36** | Sealed-envelope admission is never weaker than plaintext admission | Before decryption: envelope decode, whole-envelope ≤ 256 KiB, chain id, SCIP-3 fee fields, salt uniqueness (AEAD nonce reuse guard), replay by sealed txid **in the pending pool and in the canonical chain** (O(1) `txid → (height, index)` index). After decryption: full `verify_transaction` (signature, gas limits, init code) + nonce-chain check before any state change; failure emits the honest `SealedInvalid` receipt, never `Success`. | `validate_sealed_admission`, `validate_salt_uniqueness`, `open_sealed` (`encrypted.rs`); `apply_block_with_sealed` (`state/inner.rs`); `src/mempool/sealed.rs::insert`; `src/blockchain/blockchain_facade.rs::apply_tx`; `src/blockchain/block_executor.rs::validate_and_apply`; `crates/strangecoin-net/tests/sealed_wire.rs`; `tests/sealed_mempool.rs` |

## Regression status

Baseline #1..#30 remain enforced. The new `Transaction::Sealed` variant is
handled explicitly in every downstream match (RPC/ETH JSON, explorer/indexer
model, VM host calls, batch, state apply/unapply, gas accounting); no
plaintext payload is exposed through RPC, REST, MCP or ACP surfaces.

Honest gaps carried into `S5-VER-P01` (not claimed as enforced):
- **V-61** shared-holder-key compromise / public devnet seed retroactively
  reveals all sealed payloads (`docs/stage5/THREAT_MODEL_STAGE5.md`).
- Deferred receipts are keyed by sealed txid but the S3-P09 index still points
  at the inclusion height, so `eth_getTransactionReceipt` is tip-only and
  cannot locate a reveal-time receipt; `tip_receipts()` does expose it.
- `confirmations` is a node parameter that must match across validators until
  a SCIP fixes it as a consensus constant (ADR-0040 Amendment B).
- The three sealed fuzz targets are wired into `fuzz/Cargo.toml` and the
  nightly matrix; coverage-guided runs are **CI-only** (cargo-fuzz cannot be
  built on this Windows host — pre-existing FBP from S2-P21), so their green
  status is not locally verified.
- **Pre-existing S5-core-P03 debt (not introduced by S5-core-P04)**: a full
  `cargo test -p strangecoin` run on this tree still has multiple failures in
  legacy regtest tests whose fixtures submit `max_fee_per_gas = 0` after the
  fee market became active (`invalid fee fields: max_fee_per_gas 0 below base
  fee 512` in `tests/acp_messages.rs`, `acp_settlement.rs`, `agent_acp_relay.rs`,
  `agent_rpc.rs`, `chain_id.rs`, `cli_wallet.rs`, `consensus_version.rs`,
  `double_spend.rs`, `emission.rs`, `events.rs`, `faucet.rs`, `indices.rs`,
  `mempool_persistence.rs`, `network.rs`, `per_block_writes.rs`, `pow.rs`, …
  plus `account_codec_migration.rs`). `eip1559.rs`, `genesis_key.rs`,
  `sealed_mempool.rs` and all core/net suites are green. Repairing every
  fee-unaware fixture is outside S5-core-P04 scope and is recorded here
  rather than silently claimed green.
