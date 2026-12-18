# ADR-0040: Threshold encryption mempool (v1 trusted key holder)

## Status

Accepted (2026-12-14) — `S5-core-P04` (`analytics/prompt-stage5.md` §S5-core-P04).
This ADR and the SCIP-0005 update are committed **before** the code commit per
the Stage 5 amendment-first gate (§3 #2, BF-S4-P09 process debt from
`analytics/retro-stage4.md` §5). Hard prerequisites: ADR-0037 (on-chain
activation registry), ADR-0039 (SCIP-3 fee fields), and the SCIP-0005 Draft
committed by S5-core-P01.

**Numbering FBP:** `analytics/ROADMAP.md` §Stage 7 reserves ADR-0040 for
"Slashing conditions", but Stage 5 has already taken 0037 (SCIP signaling),
0038 (tail emission) and 0039 (EIP-1559) from that planned range. This ADR
uses 0040 exactly as specified by `prompt-stage5.md` (the renumbering precedent
of Stage 2/3); the Stage 7 ADR list must be renumbered when that stage opens.
This is recorded here rather than silently shifted.

## Context

The Stage 1 `EncryptedMempool` is a documentation-only placeholder
(`analytics/ARCHITECT.md:210`, `analytics/ROADMAP.md:925`); no Rust seam exists.
The live `src/mempool/mod.rs` is a plaintext pool: every transaction in it is
readable by the miner when `BlockExecutor::mine_block` selects transactions
(`src/blockchain/block_executor.rs:831`), so frontrunning (V-8) and sandwich
attacks (V-10) are possible for any pending transaction. DKG is an explicit
Stage 6+ research risk (`prompt-stage5.md` §5), so v1 must use a trusted key
holder without pretending to be threshold-decentralised.

Constraints that shape the decision:

- Pure core must stay 0 I/O (`prompt-stage5.md` §0); the envelope codec,
  `txid` rule, admission rules and AEAD wrapper belong in
  `crates/strangecoin-core/src/mempool/encrypted`, with all I/O in the node.
- No new hand-written crypto: reuse RustCrypto `ChaCha20-Poly1305`, already
  resolved at `=0.11.0` in `Cargo.lock` through `snow =0.10.2`. Pin it exactly
  as a direct dependency of `strangecoin-core` (Stage 5 pin policy §0).
- Determinism (§0, V-21 extension): no wall clock and no RNG in any
  consensus/encoding path; the AEAD nonce and the key are derived from
  injected values (salt / node seed), never from `OsRng` at reveal time.
- `STAGE5_SCIP_VERSIONS` (`src/governance/mod.rs:14`) allocates SCIP-5 →
  consensus version 4; activation must come from the S5-core-P01 registry,
  never from a config flag. Genesis hashes change with a format bump —
  pre-mainnet, allowed with an explicit Changelog 5.0.0 breaking entry.

## Decision

### 1. Envelope and AEAD reuse

A sealed transaction is a canonical binary envelope:

```
format_version:u8 (=1) | chain_id:u32 BE | max_fee_per_gas:u64 BE |
max_priority_fee_per_gas:u64 BE | sealed_len:u32 BE |
nonce_commitment:[u8;32] | salt:[u8;32] | ciphertext:sealed_len bytes
```

The open prefix (everything before `ciphertext`) is the AEAD associated data:
tampering with the fee bid, chain id, size, nonce commitment or salt makes the
 Poly1305 tag check fail at reveal. The ciphertext is
`ChaCha20Poly1305::encrypt(plaintext = canonical serialize_transaction_signed(tx),
nonce = blake3(salt)[0..12], aad = open prefix)`; the 16-byte tag is inline.
The nonce is a pure function of the caller-supplied unique `salt` — no RNG in
the path. `salt` uniqueness is the caller's (client/devnet tooling) contract
and is checked by the duplicate rule below; a repeated salt with a different
ciphertext is rejected as a commitment collision.

### 2. Commitment / txid (extension of invariant #12)

`sealed_txid = blake3(ciphertext || salt)`; the plaintext txid is not
derivable from the envelope. Receipts, mempool indices and gossip dedup use
the sealed txid up to reveal. `Transaction::Sealed` carries the open envelope
plus the sealed bytes; `txid()` returns the sealed commitment. This extends
invariant #12 ("txid = commitment over canonical transaction bytes") to the
ciphertext path and is recorded as candidate #36 for S5-VER-P01.

### 3. Admission rules (validation is not weakened)

Before decryption the node checks only what is observable: envelope decode,
size caps (`MAX_TX_SIZE = 256 KiB`, same cap as plaintext gossip), `chain_id`,
`validate_tx_fee_fields` (SCIP-3 base-fee floor / tip bounds), salt uniqueness,
nonce-commitment shape and replay by sealed txid. Signature, nonce-chain and
balance checks happen **after** decryption. Oversize, malformed envelope or
malformed AEAD tag ⇒ fail-closed rejection plus a protocol-violation peer
penalty (dedicated rate bucket, see §6).

### 4. Inclusion and deferred execution

A block at height `H` may include `Transaction::Sealed` (new canonical tag
`TX_TAG_SEALED = 3`, `FORMAT_VERSION` 9 → 10). Its payload is **not**
decrypted and not executed at `H` — the miner sees only the open fee bid, so
reordering around the payload is impossible. When the block reaches
`N` confirmations (height `H + N`, `N` from `[mempool] confirmations`,
height-based), the trusted holder decrypts the envelope and the inner
transaction executes in the block at `H + N`, with its receipt keyed by the
sealed txid. Invalid decrypt (tag failure or a decoded plaintext that fails
full validation) ⇒ `TxStatus::SealedInvalid` receipt, no state change, and
the bid fee is forfeited. There is no slashing in PoW v1 — the economic
penalty is the loss of the bid fee; this is an honest limitation, not a
security guarantee.

### 5. Activation and configuration

`[mempool] encrypted_mode` (default `false`), `confirmations = N` (default 8)
and `key_source = "node_seed"`. Inclusion/reveal rules are active only at
heights whose `consensus_version >= 4` (SCIP-5 registry activation from
ADR-0037). Before activation a sealed tx is rejected as an unknown type.
Regtest/devnet may force activation with `force_scip_activation(5, H)` under
the existing `chain_id == 3` guard (`src/blockchain/consensus_manager.rs:107`);
mainnet/testnet have only honest signaling.

### 6. Wire surface

`MSG_SEALED_TX = 0x19` (next free tag after the witness-v2 pair `0x17/0x18`),
capability `EncryptedMempool = 0x80` in HELLO, `MessageType::SealedTx` with
its own token bucket, and malformed-ciphertext → `record_protocol_violation`.
The surface is independent of `MessageType::AcpRelay` and the ACP tags
`0x0E..=0x11`; no ACP wire/code path is reused.

### 7. Key holder and residuals

v1 key = `blake3(node_seed || "encrypted_mempool_v1")`, derived by the node
layer (never stored in config, never logged). Compromise of the holder exposes
all sealed payloads retroactively: **V-61**, recorded in
`docs/stage5/THREAT_MODEL_STAGE5.md`. DKG threshold keys, slashing and any
claim of decentralised decryption are explicitly Stage 6+ residuals in
`docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`. `SealedInvalid` is an honest
terminal status (receipt never reports `Success`), extending `TxStatus` with
canonical byte `4` (this changes `receipts_root` — pre-mainnet breaking).

## Consequences

### Positive

- Miner/gossip selection sees only fee bid, size, chain id and nonce
  commitment: V-8/V-10 are mitigated for participating transactions.
- All encoding and admission rules are pure core functions, reproducible and
  fuzzable; no RNG or wall clock enters consensus state.
- Trusted key holder is a deterministic node-seed subkey — no new key file,
  no ceremony, no new attestation surface for v1.

### Negative

- Single key holder is a trust and retroactive-decryption risk (V-61).
- Invalid decrypt loses the bid fee but cannot be slashed in PoW v1.
- `FORMAT_VERSION` bump, a new transaction tag and a new receipt status are
  pre-mainnet breaking changes: genesis hashes and golden vectors regenerate.
- Deferred execution means a sealed tx affects state `N` blocks after
  inclusion — wallets/explorers must not report it as pending state earlier.

### Neutral

- Opt-in: default configuration is unchanged and behaves exactly as before.
- ACP, fee market and tail emission paths are untouched apart from the shared
  fee-field validator.

## Alternatives

- **Full DKG threshold keys in v1** — rejected: Stage 6+ research risk
  (ROADMAP), no audited DKG dependency, no mainnet freeze to anchor a SCIP.
- **Encrypt the whole transaction including fee bid** — rejected: breaks the
  fee-floor/RBF admission rules and lets spam into the pool unpriced.
- **Reuse the ACP wire tags / rate bucket** — rejected: different trust
  domain; cross-contamination would weaken both V-44 and the sealed bucket.
- **Reuse `Failed` for invalid decrypt** — rejected: KГ requires an honest
  distinct `SealedInvalid` receipt, never an implicit success.

## Amendment A — shared holder key (2026-12-14)

**Problem.** §7 derives the AEAD key from each node's own long-term seed.
Two validators with different seeds compute different keys: only one can
decrypt at `H + N`, and a key-less validator computes a different
`receipts_root` and rejects the block. A per-node identity key is therefore
incompatible with a single canonical chain after SCIP-5 activation.

**Decision.** The v1 AEAD key is `derive_key(holder_seed) =
blake3(holder_seed || "encrypted_mempool_v1")`, where `holder_seed` is a
**shared 32-byte holder secret**, identical on every validating node while
SCIP-5 is active. It is not the P2P identity seed and is never written to
`config.toml`, never logged, and never derived from the P2P `node_seed`:

- `chain_id == 3` (regtest/devnet): `holder_seed = blake3(DEVNET_ONLY_MNEMONIC)`
  (`src/devnet_core.rs`). The seed is public **DEVNET ONLY** — devnet nodes
  share it deterministically, so no ceremony is required.
- testnet/mainnet: `holder_seed` is read from the operator-provisioned
  keystore file `keystore/node/sealed_holder_seed` (hex), distributed
  out-of-band to all validators. Absence of the file with
  `[mempool] encrypted_mode = true` is a **fail-closed startup error**, never
  a silently disabled or per-node-derived key.

All validators must hold the same key; a node that cannot load it refuses to
start in encrypted mode. Before SCIP-5 activation the key is unused and sealed
transactions are rejected as unknown type. The public devnet seed means a
devnet observer can decrypt (v1 DEVNET ONLY honesty note); the economic
mitigation is for the *mining path*, which sees only the open bid. Mainnet
confidentiality requires the Stage 6+ DKG threshold scheme and is not claimed
here. V-61 is extended to "compromise (or public exposure) of the shared
holder seed retroactively reveals all sealed payloads". DKG/slashing remain
Stage 6+ residuals. The net `sealed_mempool_seed()` HKDF helper is replaced by
the core `derive_key` function so there is one derivation path.

## Amendment B — v1 reveal honesty notes (2026-12-14)

Two details of the reference implementation are recorded explicitly rather
than silently papered over:

1. **Bid-fee forfeiture is not collectible in v1.** The open envelope carries
   a fee *bid* but no sender; at inclusion no fee is reserved (the payload is
   unseen), and on invalid decrypt the sender remains unknown. Therefore an
   invalid reveal produces an honest `SealedInvalid` receipt with **no state
   change and no fee charged**. The previously claimed "bid fee is forfeited"
   is deferred to a v2 deposit mechanism (Stage 6+): a sender-funded deposit
   in the open prefix would be needed, but balance checks before decryption
   contradict §3. The economic penalty in v1 is exclusion plus the wasted
   inclusion slot — documented, not a guarantee.
2. **`confirmations` is a node parameter that must match across validators.**
   Deferred execution changes receipts and state at `H + N`, so two validators
   with different `[mempool] confirmations` would diverge. Regtest/devnet uses
   the shared default (8); testnet/mainnet operators must agree on the value
   out-of-band until a SCIP fixes it as a consensus constant (Stage 6+).

## Related

- `docs/SCIP/scip-0005-threshold-mempool.md` (Draft → design fixed here + Amendments A/B)
- `docs/ADR/0037-scip-signaling-and-activation-registry.md`
- `docs/ADR/0039-eip1559-fee-market.md` (fee bid fields, SCIP-3)
- `analytics/prompt-stage5.md` §S5-core-P04, §3 #2, §5
- `analytics/ARCHITECT.md` §3.5, §7.4; `analytics/ROADMAP.md` Этап 5
- `docs/stage4/INVARIANTS_ENFORCED.md` (invariant #12; candidate #36)
- `docs/stage5/THREAT_MODEL_STAGE5.md` (V-61), `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`
