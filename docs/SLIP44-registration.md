# SLIP-44 coin_type registration draft — Strangecoin

**Status:** Draft (2026-12-01, S4-core-P02). **Not submitted.** Registration is
an ops action outside the code track (ADR-0028 Decision 2, Amendment A).

## Requested entry

| Field | Value |
|-------|-------|
| Registered coin type | **TBD** (request `1234`, currently an unregistered placeholder) |
| Name | Strangecoin |
| Path | `m/44'/1234'/account'/change/address_index` until registration |
| Curve | secp256k1 (ADR-0001; ECDSA, bech32 `sc1`/`tsc1`/`rsc1`) |
| Consensus chain id | 1 mainnet / 2 testnet / 3 regtest (independent of coin_type) |
| Derivation library | `bip32 =0.5.3` (k256 backend) in `crates/strangecoin-wallet/` |
| Reference | [ADR-0028](../ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md) Amendment A |

## Rationale

Strangecoin is a PoW Layer-1 with secp256k1 EOAs and bech32 addresses. Agent
runtimes derive per-agent and per-session keys (ADR-0028 Decision 2), so a
stable SLIP-44 coin_type is required for interoperable hardware-wallet and SDK
derivation paths.

## Conflict check

`1234` appears in the SLIP-44 registry as a placeholder used only in
Strangecoin documentation (`docs/spec/agent_integration.md`, ADR-0028). The
registration PR must confirm the number is unclaimed. If claimed, choose a new
number and amend ADR-0028 with an explicit migration decision for existing
devnet/regtest keys — never silently change derivation in a release.

## Submission checklist (ops)

- [ ] Verify `1234` is unclaimed in `slip-0044.md`; otherwise select a free number.
- [ ] Open PR against `satoshilabs/slips` adding the table row above.
- [ ] On merge, amend ADR-0028 with the registration link and final number.
- [ ] Update `docs/spec/agent_integration.md` §2.4 and AGENTS.md Stage 4 Pin Policy.

## Non-goals

- No consensus change: coin_type is wallet-layer metadata only.
- No on-chain registry of agents (ARCHITECT.md §19.7 anti-goal).
- No BIP-39 semantic change: the Russian wordlist is Strangecoin-local until
  (and unless) an official Russian list is registered with BIP-39.
