---
scip: 5
title: Threshold encryption mempool activation
status: Draft
consensus_version: TBD (allocated by SCIP activation registry)
activation_height: TBD (signaled via S5-core-P01 mechanism)
author: strangecoin team
discussions: https://github.com/Reider85/strangecoin/issues
created: 2026-12-13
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

1. Envelope: open part `{fee bid, size, chain_id, nonce-commitment}`, sealed
   payload encrypted with AEAD ChaCha20-Poly1305 (reuse the Stage 2 primitive,
   no new crypto dependency); `txid = blake3(ciphertext || salt)` extends
   invariant #12 to the sealed path.
2. Validation before decryption (unchanged strictness): size caps, dedup /
   replay by ciphertext-txid, fee floor from SCIP-0003. Signature, nonce and
   balance are validated after decryption only.
3. Decryption is height-based: included ciphertext is decrypted after N
   confirmations; invalid decrypt produces a `SealedInvalid` receipt, never
   a silent success, and the miner forfeits the bid fee (v1 has no slashing —
   documented limitation).
4. `MessageType::AcpRelay`-independent wire tag; separate rate-limit bucket
   and peer penalty for malformed ciphertext.
5. `[mempool] encrypted_mode` is opt-in and default off; consensus activation
   via the `S5-core-P01` registry at `activation_height`.
6. DKG threshold keys are explicitly Stage 6+ residual.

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
