---
scip: 5
title: Threshold encryption mempool activation
status: Draft
consensus_version: 4 (pre-mainnet allocation in STAGE5_SCIP_VERSIONS; final allocation by activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism; regtest/devnet override at small heights)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
updated: 2026-12-17 (S5-core-P04 / ADR-0040 design decisions)
---

# SCIP-0005: Threshold encryption mempool activation

## Abstract

Activate an optional encrypted mempool regime in which a transaction's
contents are hidden from the miner until inclusion plus N confirmations,
mitigating frontrunning (V-8) and sandwich attacks (V-10) for participating
transactions. This SCIP reserves the activation slot and fixes the v1
semantics; implementation lands in `S5-core-P04` (ADR-0040).

## Motivation

- Public mempools let a miner reorder around a victim transaction.
- DKG is a Stage 6+ research risk: v1 uses a trusted key holder (node keystore
  subkey) with an honest compromise residual (V-61).

## Specification

1. Envelope: open part `{fee bid (max_fee_per_gas, max_priority_fee_per_gas),
   gas_limit, size, chain_id, nonce-commitment, salt, aead_nonce}`, sealed
   payload encrypted with AEAD ChaCha20-Poly1305 (reuse the Stage 2 primitive,
   direct exact pin `=0.11.0`, no new C dependency); AAD is the canonical open
   part; `txid = blake3(ciphertext || salt)` extends invariant #12 to the
   sealed path. Plaintext is the canonical signed serialization of one inner
   `Transfer`/`Create`/`Call`; the inner fee fields and `chain_id` must match
   the open part and `blake3(sender || nonce_be) == nonce_commitment`.
2. Validation before decryption (unchanged strictness): size caps
   (`MAX_SEALED_PAYLOAD = 128 KiB - 256 B` so carrier and reveal both stay
   within `MAX_TX_SIZE`), dedup / replay by ciphertext-txid, fee floor from
   SCIP-0003, `chain_id`. Signature, nonce and balance are validated after
   decryption only.
3. Deferred execution (ADR-0040 §4): a block at height `H` includes a
   `Sealed` carrier (no fee charged; receipt `SealedPending`); at
   `height >= H + SEALED_REVEAL_DELAY (2)` a `Reveal` transaction may be
   included with the opened plaintext and key. Pure verification checks the
   delay, commitment and AEAD tag; the node checks carrier existence and
   uniqueness against its chain view. An invalid reveal yields a
   `SealedInvalid` receipt (canonical byte 5), never a silent success: the
   inner transaction does not execute and the miner earns no fee (v1 has no
   slashing — documented limitation). A valid reveal executes the inner
   transaction under normal fee/gas rules; the receipt carries the ciphertext
   `txid` so the transaction is traceable across inclusion and reveal.
4. Wire: `FORMAT_VERSION` 9 → 10 with `TX_TAG_SEALED` / `TX_TAG_REVEAL`;
   independent relay tag `0x19` (`SEALED_TX`, feature `encrypted`) and HELLO
   capability bit `0x80` (`EncryptedMempool`); a separate rate-limit bucket
   (`encrypted_tx`, default `"1000/10s"`) and peer penalty for malformed
   ciphertext.
5. `[mempool] encrypted_mode` is opt-in and default off (mainnet fail-closed
   at config validation; testnet/regtest opt-in); consensus activation via
   the `S5-core-P01` registry at `activation_height` under
   `consensus_version >= 4`. Before activation the new transaction types are
   rejected as unknown.
6. Key holder v1 is a deterministic node keystore subkey
   (`blake3(node_identity_subkey_seed || "encrypted_mempool_v1")`, the seed
   derived from the long-term node identity); the key never enters
   `config.toml`. DKG threshold keys are explicitly Stage 6+ residual (V-61).
7. The pending-reveal queue is chain-derived: no new `State` field and no
   snapshot format change; deviations from the initial outline (FBP) are
   recorded in ADR-0040.

## Rationale

Keeping fee bid and nonce commitment in the clear lets existing fee market
and replay rules work without decrypting; sealing only the payload bounds the
MEV surface while preserving deterministic consensus validation. Deferred
execution makes the decryption boundary a height condition rather than an
operator's promise.

## Backward Compatibility

Opt-in hard-fork rules gated by activation height: before activation, sealed
transactions are rejected as unknown type; afterwards, both plain and sealed
paths are accepted. Old nodes cannot follow the chain past activation because
`FORMAT_VERSION` 10 is rejected by v4 binaries.

## Reference Implementation

`crates/strangecoin-core/src/mempool/encrypted` (pure codec/rules/reveal
verification), node-layer `src/mempool/encrypted.rs` (pool + trusted
decryptor), `crates/strangecoin-net/src/protocol/encrypted.rs` (tag 0x19),
fuzz target `encrypted_envelope_decode`, `S5-core-P04`,
`docs/stage5/THREAT_MODEL_STAGE5.md` V-61 (by `S5-VER-P01`).
