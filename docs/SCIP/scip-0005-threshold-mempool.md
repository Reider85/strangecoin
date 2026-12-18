---
scip: 5
title: Threshold encryption mempool activation
status: Draft — v1 semantics fixed by ADR-0040 (2026-12-14)
consensus_version: 4 (STAGE5_SCIP_VERSIONS, ADR-0037 registry)
activation_height: TBD (signaled via S5-core-P01; regtest override force_scip_activation(5, H))
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
updated: 2026-12-14 (S5-core-P04 / ADR-0040 design decisions + Amendment A: shared holder seed)
---

# SCIP-0005: Threshold encryption mempool activation

## Abstract

Activate an optional encrypted mempool regime in which a transaction's
contents are hidden from the miner until inclusion plus N confirmations,
mitigating frontrunning (V-8) and sandwich attacks (V-10) for participating
transactions. This SCIP reserves the activation slot and fixes the v1
semantics; implementation lands in `S5-core-P04`.

## Motivation

- Public mempools let a miner reorder around a victim transaction.
- DKG is a Stage 6+ research risk: v1 uses a trusted key holder (node keystore
  subkey) with an honest compromise residual.

## Specification

1. Envelope: canonical `format_version=1 | chain_id | max_fee_per_gas |
   max_priority_fee_per_gas | sealed_len | nonce_commitment | salt |
   ciphertext`; the open prefix is the AEAD associated data, ChaCha20-Poly1305
   (`chacha20poly1305 =0.11.0`, reused from the snow dependency graph), nonce
   = `blake3(salt)[0..12]` (pure, no RNG); `txid = blake3(ciphertext || salt)`
   extends invariant #12 (candidate #36).
2. Validation before decryption (unchanged strictness): envelope decode,
   `MAX_TX_SIZE` cap, chain id, SCIP-0003 fee fields, salt uniqueness and
   dedup/replay by ciphertext-txid. Signature, nonce and balance are validated
   after decryption only.
3. Inclusion adds `Transaction::Sealed` (`TX_TAG_SEALED = 3`,
   `FORMAT_VERSION` 9 → 10); the payload is not decrypted at inclusion height.
   Decryption is height-based: at `inclusion + N` confirmations (N from
   `[mempool] confirmations`, default 8) the inner tx executes with a receipt
    keyed by the sealed txid. Invalid decrypt → `TxStatus::SealedInvalid`
    (canonical byte 4, never success), no state change; no fee is collected
    (the sender is unknown before decryption — ADR-0040 Amendment B; a
    sender-funded deposit belongs to Stage 6+). v1 PoW has no slashing.
    Validators must share the same `confirmations` value until a SCIP fixes it
    as a consensus constant.
4. Independent wire tag `MSG_SEALED_TX = 0x19`, capability `EncryptedMempool`
   = `0x80`, `MessageType::SealedTx` dedicated rate bucket and peer penalty
   for malformed ciphertext; no ACP wire/bucket reuse.
5. `[mempool] encrypted_mode` is opt-in and default off; consensus activation
   requires `consensus_version >= 4` from the `S5-core-P01` registry
   (SCIP-5), regtest/devnet-only override via `force_scip_activation(5, H)`.
6. Trusted key holder v1 = shared holder seed subkey
   `blake3(holder_seed || "encrypted_mempool_v1")` (ADR-0040 Amendment A).
   The same holder secret is installed on every validating node: deterministic
   `blake3(DEVNET_ONLY_MNEMONIC)` on regtest/devnet, an out-of-band
   `keystore/node/sealed_holder_seed` on testnet/mainnet, fail-closed if
   unavailable in encrypted mode. It is not the per-node P2P identity seed.
   Compromise or public exposure (devnet) is V-61; DKG threshold keys and
   slashing are explicitly Stage 6+ residuals.

## Rationale

Keeping fee bid and nonce commitment in the clear lets existing fee market
and replay rules work without decrypting; sealing only the payload bounds the
MEV surface while preserving deterministic consensus validation.

## Backward Compatibility

Opt-in hard-fork rules gated by activation height: before activation, sealed
transactions are rejected as unknown type; afterwards, both plain and sealed
paths are accepted. Old nodes cannot follow the chain past activation.

## Reference Implementation

`crates/strangecoin-core/src/mempool/encrypted` (pure codec/rules),
node-layer pool + trusted decryptor, fuzz targets, `S5-core-P04`,
`docs/stage5/THREAT_MODEL_STAGE5.md` V-61.
