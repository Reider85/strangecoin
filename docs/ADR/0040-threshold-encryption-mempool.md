# ADR-0040: Threshold encryption mempool (MEV mitigation, v1 trusted key holder)

## Status

Accepted (2026-12-17) — `S5-core-P04` (`analytics/prompt-stage5.md` §S5-core-P04).
This ADR and the SCIP-0005 update are committed **before** the code commit per
the Stage 5 amendment-first gate (§3 #2, BF-S4-P09). ADR-0037 (on-chain
signaling + activation registry), ADR-0039 (EIP-1559 fee market, fee floor)
are hard prerequisites: SCIP-5 activation is allocated by the P01 registry
(`STAGE5_SCIP_VERSIONS` entry `(5, 4)` → `consensus_version = 4`), never by an
out-of-band flag.

## Context

The mempool is fully public: every pending transaction is relayed in the clear
and ordered by the miner, so frontrunning (V-8) and sandwich attacks (V-10)
remain open. `SCIP-0005` (`docs/SCIP/scip-0005-threshold-mempool.md`) reserves
the activation slot and fixes the v1 outline; the ARCHITECT §7.4 target is a
threshold-encrypted mempool in which contents are hidden from the miner until
inclusion and decryption after N confirmations.

Facts that constrain the design:

- There is no conformance-grade threshold-decryption (DKG) infrastructure.
  DKG is a Stage 6+ research residual; v1 uses a **trusted key holder** (a
  node keystore subkey), with the compromise risk recorded as V-61.
- Determinism (V-21 extension): no wall clock, no RNG in consensus paths;
  decryption timing must be height-based.
- Invariant #12 (txid commitment): the sealed path needs its own commitment
  formula — `txid = blake3(ciphertext || salt)` (SCIP-0005 §1).
- Validation strictness must not weaken: size caps, replay/dedup and fee
  floor are checked before decryption; signature, nonce and balance are
  validated only after decryption.
- `FORMAT_VERSION = 9` after ADR-0039; genesis hashes are pinned in
  `consensus.rs` and regenerate on every format bump.
- Existing receipt statuses are `Success`/`Reverted`/`OutOfGas`/`Failed`
  (canonical bytes 0..3). The sealed path needs honest non-success statuses.
- Reusing the AEAD primitive: `snow =0.10.2` already pulls
  `chacha20poly1305 0.11.0` (`Cargo.lock`); it is not exposed as a standalone
  helper. A direct exact pin `chacha20poly1305 = "=0.11.0"` reuses the same
  audited primitive and version with no new C build.

## Decision

### 1. Activation source and gate

- **Core (pure):** `encrypted_active = block.consensus_version >=
  ENCRYPTED_MEMPOOL_CONSENSUS_VERSION (= 4)`; no registry access, no I/O.
- **Node (authoritative):** mining and admission use
  `ConsensusManager::expected_version(height) >= 4`.
- Before activation `Sealed`/`Reveal` transactions are rejected as unknown
  types, the relay tag `0x19` is not advertised and the capability bit `0x80`
  is not set. `validate_version_order` keeps the max-version predicate
  equivalent to the per-SCIP predicate while Stage 5 versions activate in
  allocation order (same trade-off as ADR-0038/0039).
- Regtest/devnet use the P01 registry override at small heights
  (`sc devnet scip activate 5 --at <height>` or the devnet start flag);
  mainnet/testnet activation height is TBD until the mainnet freeze.
- `[mempool] encrypted_mode` is opt-in, default `false`; `Config::validate`
  rejects it on mainnet (fail-closed until DKG/SCIP-5); testnet/regtest may
  opt in (activation still requires the registry gate at `consensus_version
  >= 4`).

### 2. Envelope (open part + sealed payload)

`SealedTx` (new `Transaction` variant, `TX_TAG_SEALED`):

| Field | Encoding | Visibility |
|-------|----------|------------|
| `chain_id` | u32 BE | open |
| `max_fee_per_gas`, `max_priority_fee_per_gas` | u64 BE each | open (fee bid) |
| `gas_limit` | u64 BE | open (declared budget for the floor/ordering) |
| `payload_size` | u32 BE | open (declared plaintext size, capped) |
| `nonce_commitment` | 32 bytes | open: `blake3(sender || nonce_be)` |
| `salt` | 32 bytes | open |
| `aead_nonce` | 12 bytes | open |
| `ciphertext` | length-prefixed bytes | sealed (ChaCha20-Poly1305 output incl. 16-byte tag) |

- `txid(sealed) = blake3(ciphertext || salt)` — invariant #12 extends to the
  sealed path. `tx_root` commits to this ciphertext-txid.
- Plaintext is the canonical signed serialization of exactly one of the
  existing inner transaction variants (`Transfer`/`Create`/`Call`). Inner
  `max_fee_per_gas`, `max_priority_fee_per_gas`, `gas_limit` (Transfer uses
  `TRANSFER_GAS_COST`) must match the open fee bid; `chain_id` must match;
  `blake3(inner.sender || inner.nonce_be) == nonce_commitment`.
- AAD is the canonical encoding of the open part
  (`serialize_sealed_open`), binding the fee bid, `chain_id`, size and
  nonce-commitment to the ciphertext. The encrypted inner signature is part of
  the plaintext, so signature validity is a post-decryption check only.
- Caps: `MAX_SEALED_PAYLOAD = 128 KiB - 256 B` so both the sealed carrier
  (payload + 134 B envelope overhead) and the reveal (2 × payload + 210 B, the
  ciphertext is duplicated) stay within the network `MAX_TX_SIZE` cap
  (256 KiB); `payload_size` must equal the opened plaintext length.

### 3. Key holder (v1) and AEAD

- v1 key holder = node keystore-derived subkey, derived deterministically
  from the node identity: `key = blake3(seed || "encrypted_mempool_v1")` where
  `seed` is the node identity's deterministic subkey seed
  (`NodeKeypair::agent_subkey_seed()`, itself derived from the long-term seed
  — same domain-separation pattern as `escrow_submitter_v1`). The key never
  appears in `config.toml`; the long-term seed stays in the keystore.
- `seal(plaintext, open_fields, key, aead_nonce) -> ciphertext` and
  `open(ciphertext, open_fields, key, aead_nonce) -> plaintext` are pure core
  functions over `chacha20poly1305::ChaCha20Poly1305` (32-byte key, 12-byte
  nonce, 16-byte tag appended by the crate). No clock/RNG in the codec.
- The node exposes a `Decryptor` seam: the production path releases plaintext
  only at the reveal height (see §4); tests inject a mock to prove that the
  mining path never sees the payload before inclusion + N confirmations.
- **DKG is explicitly a Stage 6+ residual** (V-61): v1 trusts the key holder
  not to decrypt early or collude. The AEAD still detects tampering and the
  source signature still gates execution; an honest key holder is assumed.

### 4. Deferred execution: include at H, reveal at H+N

`SEALED_REVEAL_DELAY = 2` (height-based, consensus constant).

- At height `H` a block may include a `SealedTx` carrier (from the encrypted
  pool). It changes no balances/nonces and charges no fee (balance is only
  validated after decryption, SCIP-0005 §2). Its receipt is `SealedPending`
  (new canonical status byte 4), `gas_used = 0`.
- `RevealTx` (new `Transaction` variant, `TX_TAG_REVEAL`) carries:
  `chain_id`, `sealed_txid`, `sealed_height`, `open` (the open fields),
  `ciphertext` (duplicated for self-contained pure verification), `aead_nonce`
  (inside `open`), `key`, and `plaintext`.
- A `Reveal` is admissible only in a block at `height >= sealed_height +
  SEALED_REVEAL_DELAY`; earlier inclusion is rejected. The node additionally
  verifies against its chain view that `sealed_height` actually holds a
  `SealedTx` with `txid == sealed_txid` and matching `open`/`ciphertext`, and
  that the same carrier has not been revealed before (dedup by
  `sealed_txid`).
- **Pure core verification** (`core::mempool::encrypted::verify_reveal`):
  1. `block.index >= sealed_height + SEALED_REVEAL_DELAY`;
  2. `blake3(ciphertext || salt) == sealed_txid`;
  3. AEAD open succeeds with `key` + `aead_nonce` over AAD from `open`;
  4. opened bytes decode to a canonical signed inner `Transfer`/`Create`/`Call`
     (nested `Sealed`/`Reveal` rejected);
  5. `payload_size == plaintext.len()`, `chain_id` and the fee bid match the
     inner transaction, `nonce_commitment` matches.
  On failure the reveal is recorded with an honest `SealedInvalid` receipt
  (new canonical status byte 5): the inner transaction is **not** executed,
  no state changes, and the miner receives no fee (v1: no slashing — documented
  honest limitation). The block still applies and commits the receipt.
- On success the inner transaction executes at the reveal height with normal
  rules (fees charged from the inner sender to the miner/burn split, gas
  metering, receipts/logs). The execution receipt carries
  `txid = sealed_txid` so a sealed transaction is traceable by its ciphertext
  commitment across inclusion and reveal (`SealedPending` at H, terminal
  status at H+N). Undo records, value transfers and storage undo are keyed by
  the same `sealed_txid` so reorg rollback is symmetric.
- **Queue is chain-derived (FBP):** no new `State` field and no snapshot
  format change; expected reveals are a pure function of the last blocks.
  The node validates carrier existence/uniqueness against its chain view
  (bounded window scan), and the pure core validates `sealed_height` against
  the block height and commitment. A carrier that is never revealed has no
  state effect beyond its `SealedPending` receipt.

### 5. Wire format and gossip

- `FORMAT_VERSION` 9 → 10; `TX_TAG_SEALED = 3`, `TX_TAG_REVEAL = 4`;
  `HEADER_WIRE_LEN` stays 237 (no header field change — the reveal timing is
  derived from block heights and transaction bodies, not a header field).
  Genesis hashes regenerate because the shared version byte moves.
- New net tag `0x19` (`SEALED_TX`, protocol/encrypted.rs, feature `encrypted`)
  relays `SealedTx` envelopes; BIP-152/INV-style announce by ciphertext-txid
  through the existing gossip machinery plus the new relay path. `RevealTx`
  is a normal transaction (tag 0x08 / block) once public at H+N.
- New HELLO capability bit `Capability::EncryptedMempool = 0x80` (HELLO wire
  format unchanged: 20 bytes). Peers without the bit never receive sealed
  envelopes.
- Separate rate-limit bucket `MessageType::SealedTx` (`[rate_limit_per_type]
  encrypted_tx`, default `"1000/10s"`); malformed/oversize envelopes are
  fail-closed and feed peer scoring (`record_protocol_violation`).
- `BlockchainView` gains default no-op seams `mempool_sealed` /
  `insert_sealed` so the net layer stays free of node types.

### 6. Mempool and node layer

- `core::mempool::encrypted`: pure envelope codec (`serialize`/`deserialize`),
  commitment, `seal`/`open`, admission helpers (size caps, dedup by
  ciphertext-txid, `nonce_commitment` validation, fee-floor check reusing
  ADR-0039 helpers), `verify_reveal`.
- Node `src/mempool/encrypted.rs`: `EncryptedMempool` (separate from the plain
  `Mempool`, bounded `MAX_PENDING_SEALED = 1024`), dedup by ciphertext-txid,
  fee-floor gate before decryption (`max_fee_per_gas >= base_fee` when the fee
  market is active), size caps, trusted-key-holder `Decryptor` trait with the
  production key-holder implementation and a mock for isolation tests.
- Mining path: only sealed envelopes (ciphertext) are visible to block
  assembly until the reveal height; the `Reveal` is generated by the trusted
  key holder at `sealed_height + SEALED_REVEAL_DELAY` (auto-reveal in the node
  worker) and submitted as a normal transaction.
- Validation strictness: size caps, replay/dedup (ciphertext-txid), fee floor
  and chain-id are enforced pre-decryption at pool admission; signature,
  nonce and balance are enforced only on the opened inner transaction at
  reveal/execution time.
- RPC: `sc_sendSealedTransaction` (raw envelope hex → ciphertext-txid;
  typed errors `EncryptedMempoolDisabled`, `EncryptedMempoolFull`,
  `SealedDuplicate`, `SealedBelowFeeFloor`, `SealedInvalidEnvelope`),
  `sc_getSealedTransaction` (status by ciphertext-txid). Existing
  `eth_sendRawTransaction` keeps the plain path.
- Config: `[mempool] encrypted_mode = false` (default off), validated
  fail-closed on mainnet/testnet.

### 7. Determinism and fuzz

- No wall clock/RNG in encoding, sealing decision, reveal timing or ordering:
  every input is chain height or chain-derived. `seal` takes either a
  deterministic nonce derived from `blake3(open || payload || salt)` or a
  caller-supplied nonce for tests; the node path derives it deterministically
  (no OS CSPRNG).
- Fuzz target `encrypted_envelope_decode` (16th nightly target): arbitrary
  bytes must decode to `Ok` or a typed error, never panic; oversize and
  tampered AEAD tags fail closed. Local cargo-fuzz is not runnable on this
  host — coverage-guided runs are CI-only (FBPs precedent S2-P21).
- Fuzz `mcp_determinism`/canonical decoders are extended only if the new
  codec enters their feed; encrypted envelope has its own target.

## Consequences

### Positive

- Miner cannot see transaction contents before inclusion + N confirmations;
  frontrunning (V-8) and sandwich (V-10) are mitigated for participating
  transactions.
- Fee bid stays open, so SCIP-0003 fee floor and priority ordering apply
  without decryption; replay protection uses the ciphertext commitment.
- Honest receipts (`SealedPending`, `SealedInvalid`) and fail-closed
  malformed handling: nothing pretends to succeed.
- Reuses the already-locked ChaCha20-Poly1305 primitive and the P01 registry;
  no new C dependency, no header field change.

### Negative

- Hard fork (`FORMAT_VERSION` 10; `Sealed`/`Reveal` variants) — pre-mainnet
  breakage recorded in Changelog 5.0.0.
- v1 trusts a single key holder (V-61) and has no slashing: an invalid
  decrypt yields `SealedInvalid` and the miner earns no fee rather than being
  slashed.
- Deferred execution means state effects happen at H+N; queries in between
  see `SealedPending` only. Reveal is a block transaction, not an automatic
  consensus step.
- Reveals duplicate the ciphertext for self-contained pure verification
  (bandwidth cost; v1 FB P).
- Stateless witness v1/v2 paths do not cover sealed/reveal blocks (VM
  stateless replay is bounded to plain transactions); documented residual.

## Alternatives

- **DKG threshold decryption in v1** — rejected: Stage 6+ research complexity
  and no ceremony; residual documented.
- **Execute at inclusion with key-holder decryption at the block boundary
  (option B)** — rejected: contradicts the "decrypt after N confirmations"
  semantics required by SCIP-0005 §3 and ARCHITECT §7.4; would hide the
  payload only from the mempool, not commit decryption timing.
- **State-persisted deferred queue** — rejected: would add a `State` field and
  change account/snapshot formats; the chain-derived queue is deterministic
  and reorg-safe with no state format change.
- **New header field for pending reveals** — rejected: no need; heights and
  transaction bodies already commit the necessary data.
- **Null-address fee sink / tip on invalid decrypt** — rejected: supply
  accounting stays a pure deduction (ADR-0039 anti-goal); invalid reveal pays
  no miner tip.

## Residual obligations (honest)

- **DKG / threshold keys (V-61):** Stage 6+; v1 trusts the node keystore
  key holder. Compromise of the holder (or the node seed) lets contents be
  read before inclusion + N. Recorded in `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`
  by `S5-VER-P01`.
- **Slashing / economic penalty:** v1 has no slashing (PoW); the only penalty
  for an invalid reveal is the forfeited bid (miner earns nothing) and peer
  score for malformed relay.
- **Stateless witness coverage:** sealed/reveal execution is not verified by
  the Stage 3/4 stateless witness paths (VM stateless replay stays bound to
  plain transactions).

## Related

- `docs/SCIP/scip-0005-threshold-mempool.md`
- ADR-0037 (SCIP signaling + registry), ADR-0039 (EIP-1559 fee market)
- `analytics/ARCHITECT.md` §7.4 (MEV mitigation), §3.5 (mempool), §5
  (invariants #12/#19/#21)
- `crates/strangecoin-core/src/mempool/encrypted.rs`,
  `crates/strangecoin-core/src/serialize.rs`, `src/mempool/`,
  `src/blockchain/block_executor.rs`, `crates/strangecoin-net/src/protocol/encrypted.rs`
