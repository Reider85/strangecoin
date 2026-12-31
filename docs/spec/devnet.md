# Strangecoin Local Devnet (`sc devnet`)

**Status:** Implemented (2026-12-02, `[S4-core-P04]` — deviations in §7)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P04
**Related specs:** `rpc_api.md` (transport + `sc_devnetMine`), `sdk.md` (`devnet_core` reuse)
**Spec version:** 1.0
**Invariants enforced:** #10 (chain_id replay), #23 (deterministic tool output)
**Wire surface:** JSON-RPC 2.0 over loopback HTTP (`/rpc`) + WS (`/ws`)

## 1. Overview

```
sc devnet start ──► fresh/forked regtest RocksDB ──► prefund (10 × 1000)
                          │
                          └──► JsonRpcServer (eth_* + sc_*, loopback only)
sc devnet mine N ──HTTP──► sc_devnetMine("0x…") ──► craft_block_at(height × 1s)
sc devnet fork F ────────► verify_file(F, 3) ──► import(fresh DB) ──► start
```

No P2P, sync, PoW loop, GUI, or `EventBus` consumer other than WS subscriptions.
`devnet_enabled` is a facade flag set only by this CLI, never by `config.toml`.

## 2. Commands

| Command | Behavior |
|---------|----------|
| `start [--data-dir D] [--rpc-port P] [--ws-port W] [--deploy-escrow] [--explorer-port E]` | fresh devnet: genesis + prefund block at height 1, optional real `EscrowVault` deploy in a crafted block (AI-P08), RPC ready line, Ctrl-C to stop; `--explorer-port` optionally serves the read-only explorer on the same facade (BF-S4-P06, needs `--features explorer`) |
| `start --fork-from-snapshot F` | commitment-verified snapshot import (network_id 3 only), no prefund |
| `mine N [--rpc-port P]` | posts `sc_devnetMine(["0xN"])`; preflights `eth_chainId == 3` |
| `fork F` | alias for `start --fork-from-snapshot F` |
| `scip activate <id> --at <height>` | regtest-only forced `ActivationRecord` in `meta` CF (S5-core-P01, ADR-0037); opens RocksDB standalone, so the node must be stopped; `META_CHAIN_ID = 3` marker is written by `start` and `fork_from_snapshot` (BF-S5-013) |

Defaults: `D = ./devnet`, HTTP `8545`, WS `8546`; no explorer listener unless
`--explorer-port` is passed. Unknown flags, port 0, equal ports, `N = 0`,
`N > 10000` and conflicting flags fail closed. Without the `explorer` feature
the new flag fails closed instead of silently starting nothing.

## 3. Pre-funded accounts

- mnemonic: hard-coded **DEVNET ONLY** `"test test … junk"` (source, not keystore);
- paths `m/44'/1234'/<i>'/0/0`, i = 0..9 (`bip32 =0.5.3`, `bip39 =2.2.2` pins);
- one synthetic grant block at height 1: 10 unsigned transfers from
  `initial_wallet_address` (10000 raw units) to the derived `rsc1…` addresses,
  nonce 0..9, timestamp `1 × delta`, coinbase 0;
- reuse of the existing `allow_grant_blocks` height-1 signature exemption —
  **no consensus rule or genesis format change**;
- all 10 balances are visible via `eth_getBalance` immediately after `start`.

## 4. Determinism (invariant #23)

- instant mining uses `test_support::craft_block_at` with injected
  `timestamp = height × DEVNET_TIMESTAMP_DELTA_SECS` (delta = 1s), never
  `now_secs()`/`SystemTime::now()`/`OsRng` on the devnet path;
- mempool crafting is not used for `mine N` (empty blocks), so block contents
  differ only by height-derived timestamp and hash;
- the prefund block uses an injected timestamp too — two fresh devnets produce
  byte-identical blocks (verified over RPC and in the SDK);
- `sc_devnetMine` returns `{from, to, count, hashes}`; every new block publishes
  `NodeEvent::BlockApplied`, so `eth_subscribe("newHeads")` stays honest.

## 5. Fork-from-snapshot

`strangecoin_storage::{verify_file, import}` (ADR-0026) performs the 4-step
commitment verification: checksum → network id → recomputed state root → tip
hash/linkage. `expected_network_id = 3` is hard-coded: `network_id = 1/2`
snapshots are rejected with a regenerate/export-regtest hint. Import requires a
**fresh** directory and writes one atomic batch before the facade opens it.
Honest naming: no real mainnet exists; the snapshot represents a local regtest
chain, so the CLI never claims a "mainnet fork".

## 6. State mutation boundary

`ChainBackend::devnet_mine` is a **defaulted** trait method returning
`BackendError::Unsupported` ("only available on a local devnet"). Thus:

- the ordinary node's `sc_devnetMine` answers `-32044` (honest, no state change);
- fuzz/in-process mocks need no new implementation;
- only a facade with `devnet_enabled = true` and `chain_id = 3` crafts blocks;
  `set_devnet_enabled(true)` refuses any other chain id.

All write-path limits of the JSON-RPC server still apply (rate limit `-32045`,
connection budget `-32046`, request timeout `-32603`).

## 7. Fixed deviations (FBP)

1. **`sc` alias**: a second `[[bin]]` forwards to `run_async()` so the literal
   CLI form from the spec works; release/signing implications for the extra
   artifact are deferred to S4-res-P04 (not locally verifiable).
2. **No `--automine`**: the spec allows "RPC block or auto-on-transaction";
   only explicit `sc_devnetMine` is implemented. `--automine` is not claimed.
3. **Snapshot fork scope**: only `network_id = 3`; testnet/mainnet snapshots
   are rejected instead of patching their commitment.
4. **`devnet_core` location**: shared logic lives in root `src/devnet_core.rs`
   with the SDK wrapper (a separate crate would cycle through
   `test_support::craft_block_at`).
5. **Time-travel delta = 1s** (spec left the delta unspecified); 12s would
   need a retarget discussion even though regtest inherits targets.
6. **Pre-funding** uses one generalized grant block rather than 10 signed
   transfers, to keep the wall clock out of the height-1 timestamp.
 7. **Docker packaging landed in S4-res-P04**: the illustrative
    `tools/devnet/docker-compose.yml` was replaced by the root multi-stage
    `Dockerfile` + `docker-compose.yml` (docs/ops/README.md §4). Compose syntax
    is CI-checked; a live `docker compose up` smoke is unverified locally (no
    Docker daemon on the dev host). Release signing of the extra `sc` binary is
    still checked in S4-VER-P02.
8. **AI-P08 pre-deploy**: the literal "genesis-option for EscrowVault" is
   implemented as `sc devnet start --deploy-escrow` (plus
   `cargo run --example deploy_escrow -- --data-dir D` for an existing
   chain), deploying via a crafted block with the 0-based create nonce.
   `genesis.json` and its golden hash stay unchanged; the printed address
   must be copied into `[acp] escrow_contract` to enable settlement.
9. **Active fee market on a default devnet (BF-S5-013)**: `sc_devnetMine` crafts
   empty blocks, and the 10 000-SC regtest genesis cannot pay a 21 000-gas
   EIP-1559 transfer even at the base-fee floor (1). The active-fee-market e2e
   (`tests/devnet_e2e.rs`) therefore funds a deterministic DEV account in
   `Cf::State` and crafts transfer-loaded blocks via `test_support::craft_block_at`
   on a CLI-activated chain; genesis, consensus and production mining are untouched.

## 8. Verification evidence

- `tests/devnet_e2e.rs` (4): 10 prefunded balances over `eth_getBalance`;
  `mine 100` byte-identical across two processes + `timestamp = height`;
  fork state root matches the exported snapshot;
  DEV transaction (`chain_id = 3`) rejected by a testnet-config backend.
- `crates/strangecoin-sdk/tests/sdk_core.rs` (3 new): 10 deterministic accounts
  and total supply, 100-block determinism, in-process snapshot fork.
- `crates/strangecoin-api/src/sc.rs` (2 new): `-32044` on regular backends and
  strict param bounds; `fuzz/fuzz_targets/jsonrpc_decode.rs` covers the new
  method automatically.
- `src/cli/devnet.rs` (3 new) + `src/devnet_core.rs` (2 new) unit tests.
- Full `cargo test --workspace` on this Windows host remains a measured
  budget/link risk (AGENTS.md); chunked suites were run instead.

## 9. Agent devnet (`[AI-P05]`)

`cargo strangecoin agent devnet [--agents N] [--fund SC] [--out path]`
(`crates/strangecoin-cli/src/agent_devnet.rs`, `tools/devnet/agent/README.md`) is
the one-command agent onboarding surface:

1. Open a fresh in-process regtest chain with the P04 deterministic dev accounts
   (`timestamp = height × 1s`, no wall clock/RNG).
2. Derive N agent roots `m/44'/1234'/SHA256("agent-<i>")'` from the public
   DEVNET ONLY mnemonic; compute each bech32 address and compressed ACP
   `agent_id`.
3. Fund every agent with a real crafted transfer from a distinct DEV account
   (index `i` uses account `i`, 0-based) and return the canonical txid. Each
   DEV account holds exactly `DEVNET_PREFUND_AMOUNT = 1000` raw units.
4. Emit JSONL `{index, agent_id, address, acp_agent_id, txid}` to stdout or
   `--out`; this is the ACP bootstrap manifest consumed by the agent cookbook
   and `tests/agents_three_party.rs`.
5. Bounds: `agents = 1..=10` (one full funding per DEV account), `fund = 1..=1000`.
   Chain id 3 only — mainnet/testnet material is never touched.

**Multi-node mode (`--nodes N`, S5-acp-P02 / ADR-0028 Amendment H):** the
Stage-4 single-chain reclassification (BF-S4-P05 / Amendment F) is superseded
by an opt-in multi-node P2P mode. `cargo strangecoin agent devnet --nodes N
[--agents M] [--fund SC] [--out path]` starts N real nodes (Noise P2P mesh,
per-node RocksDB/keystore/port, `Capability::AcpRelay` +
`Capability::AcpRelayRecipient`) with node 0 as
bootstrap peer, relay and funder; other nodes start from node 0's
commitment-verified regtest snapshot, then converge on tip via P2P. Agents are
funded by crafted transfers announced over the mesh. `--single` (and the
no-flag default) preserves the exact AI-P05 one-chain behavior. Neither mode
calls the faucet process: funding is a deterministic dev-account transfer in
the same chain (avoiding the faucet hot-wallet nonce caveat, `docs/spec/faucet.md`
FBP 7); the faucet's `fund-agent` JSONL remains the testnet/regtest service
path for external agents. Implementation: `src/devnet_multi.rs`,
`tests/agents_three_party_multinode.rs`, `tools/devnet/agent/README.md`.
