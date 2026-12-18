# Stage 5 Threat Model — S5-core-P04 delta (sealed mempool)

**Document**: `docs/stage5/THREAT_MODEL_STAGE5.md`
**Status**: S5-core-P04 delta (V-61 added); v5.0 full model lands in `S5-VER-P01`
**Baseline**: `docs/security/THREAT_MODEL.md` v4.0 (V-43..V-60 + V-MCP-01/02),
`docs/stage4/THREAT_MODEL_STAGE4.md`

## V-61 — shared sealed-holder key compromise / devnet exposure

| Field | Assessment |
|-------|-----------|
| Threat | The v1 AEAD key is `blake3(holder_seed || "encrypted_mempool_v1")`, identical on every validating node. Compromise of the holder seed (or its public DEVNET-ONLY value on regtest) decrypts every sealed payload retroactively, including transactions already settled. |
| Mitigation (v1) | Holder seed lives in `keystore/node/sealed_holder_seed` (out-of-band distribution, never `config.toml`, never logged); on regtest it is the deterministic `DEVNET_ONLY_MNEMONIC` hash, explicitly DEVNET ONLY. Nodes with `encrypted_mode` on fail closed if the seed is unavailable. Gossip is gated by HELLO capability `EncryptedMempool`, malformed envelopes get a protocol-violation penalty, and size/fee/salt/replay checks run before decryption. |
| Residual | **Not mitigated in v1**: a stolen seed reveals history; a public devnet seed lets any observer decrypt (the mining path still sees only the open bid, so V-8/V-10 frontrunning by the miner is mitigated for participating txs). Full confidentiality requires threshold DKG keys (Stage 6+). Tracked in `docs/stage5/RESIDUAL_RISKS_STAGE6_PLUS.md`. |
| Evidence | `docs/ADR/0040-threshold-encryption-mempool.md` §7 + Amendment A; `src/mempool/sealed.rs::load_holder_seed`; `crates/strangecoin-core/src/mempool/encrypted.rs::derive_key`; `crates/strangecoin-net/src/peer/connection_loop.rs` capability gate. |

## V-8 / V-10 — frontrunning and sandwich (mitigated, participating txs only)

The mining selector (`SealedMempool::get_pending`, `BlockchainFacade::sealed_pending`)
returns only `Transaction::Sealed` envelopes — the open prefix carries fee bid,
size, chain id and a nonce commitment, never sender/recipient/amount/calldata.
Decryption is injected at the reveal boundary (height `H + N`) and performed by
the trusted holder after the payload is already ordered in a block. Evidence:
`src/mempool/sealed.rs::selection_never_reveals_payload_before_explicit_reveal`,
`tests/sealed_mempool.rs::sealed_envelope_is_revealed_only_after_n_confirmations`.

## V-14 / V-16 / V-24 — unchanged

Noise-XX transport, peer identity and sybil/eclipse defences from Stage 2 are
unaffected; sealed gossip is carried inside the same encrypted framing and
uses a dedicated rate bucket (`MessageType::SealedTx`), not the ACP bucket.
