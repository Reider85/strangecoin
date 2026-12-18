# Stage 5+ Residual Risks (after S5-core-P04)

**Document**: `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`
**Status**: Open — honest Stage 6+ research/deferred items
**Source**: `analytics/prompt-stage5.md` §S5-core-P04, ADR-0040 §7 + Amendments A/B, SCIP-0005 §6

## Threshold encryption / MEV

1. **DKG threshold keys (Stage 6+).** v1 uses one shared trusted holder seed
   (`blake3(node_seed || "encrypted_mempool_v1")` semantics, Amendment A).
   There is no distributed key generation, no committee and no threshold
   decryption. Any claim of decentralised decryption would be false.
2. **Retroactive decryption (V-61).** A compromised or publicly exposed holder
   key reveals all historical sealed payloads. On regtest the seed is public
   by design (DEVNET ONLY). Mainnet confidentiality is not provided by v1.
3. **No slashing.** An invalid reveal (`SealedInvalid`) produces no state
   change and no collectible bid fee (the sender is concealed before
   decryption). PoW v1 has no bond to slash; a sender-funded deposit needs a
   Stage 6+ design and a SCIP, and would conflict with the "balance checks
   only after decryption" rule if placed in the open prefix.
4. **`confirmations` is not yet a consensus constant.** It is a node parameter
   (default 8) that must match across validators; divergence yields different
   `receipts_root` at `H + N`. A Stage 6+ SCIP should move it into genesis /
   activation state.
5. **Receipt indexing.** Deferred receipts are keyed by the sealed txid but
   the S3-P09 `txid → (height, index)` index records the inclusion height, so
   `eth_getTransactionReceipt` cannot locate a reveal-time receipt via the
   tip-only backend. `tip_receipts()` does expose it; an index update at reveal
   height belongs to a later stage.
6. **Sealed pool is not persisted.** Unlike the plaintext mempool CF, the
   isolated sealed pool is in-memory only. A restart before inclusion loses
   pending envelopes; no snapshot/wire persistence path exists in v1.
7. **Public encrypted-mode construction.** The e2e/craft paths install the
   shared holder explicitly (devnet); there is no production ceremony or CLI
   for provisioning `keystore/node/sealed_holder_seed` beyond copying the
   file out-of-band.
8. **Malformed AEAD tag penalty.** Wire parse only checks envelope shape; a
   bad tag is discovered at reveal (no peer context), yielding `SealedInvalid`
   rather than a peer score penalty. Tag-corrupted envelopes sent on the wire
   are penalised only when the envelope shape itself is malformed.

## Non-goals unchanged

Stage 6+ items from `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` and
`docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` remain open (TLA+ network
verification, external audit, ZK-VM integration, Block-STM, multidimensional
fees, PBS, PoS migration). This document records only the sealed-mempool
carry-over introduced by S5-core-P04.
