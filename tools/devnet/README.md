# Local devnet runbook (S4-core-P04)

One-command local stand for contract and agent development. `start` launches
an isolated regtest (`chain_id = 3`) node with **only** the JSON-RPC listener:
no P2P, no sync, no PoW worker, no GUI. All keys below are **DEVNET ONLY** —
never fund them on a real network.

## Build (Windows host preamble applies — see AGENTS.md)

```powershell
$env:PATH = "C:\msys64\mingw64\bin;$env:PATH"; $env:CARGO_HOME = "C:\rt\cargo_home"
cargo build --bin sc --bin strangecoin
```

## Start

```powershell
sc devnet start --data-dir .\devnet\chain --rpc-port 8545 --ws-port 8546
# `strangecoin devnet start …` is the same command (sc is a thin alias).
```

On a fresh data directory the node commits one synthetic grant block at
height 1 that splits the regtest genesis balance across **10 deterministic
accounts × 1000 SC**. Derivation is `m/44'/1234'/<i>'/0/0`, i = 0..9, from the
hard-coded `DEVNET ONLY` mnemonic in `src/devnet_core.rs`. Addresses are
bech32 `rsc1…` and can be listed with `dev_account_addresses()` (Rust) or
read from the startup log.

The ready line reports the RPC/WS ports and data directory. Stop with Ctrl-C.

## Instant mining / time-travel

```powershell
sc devnet mine 100                 # posts sc_devnetMine(["0x64"]) to 127.0.0.1:8545
```

`sc_devnetMine <count>` is also callable directly over JSON-RPC (hex quantity,
1..=10000). Every crafted block uses `timestamp = height × 1s` — no wall
clock, no PoW loop, and the same input yields byte-identical blocks across
fresh devnets. The normal node returns `-32044` (`Unsupported`) for this
method; devnet mode is never enabled by `config.toml`.

## Fork from snapshot

```powershell
sc devnet fork .\snapshot-100-<root>.scsnap --data-dir .\devnet\forked
# equivalent: sc devnet start --fork-from-snapshot <file> --data-dir <fresh dir>
```

The S3-P13/ADR-0026 commitment verification (whole-file checksum, network id,
state root, tip linkage) runs before import; only `network_id = 3` snapshots
are accepted. **Honest naming**: this is a fork from a local regtest snapshot,
not a mainnet or testnet fork — no real production chain exists here. The
target directory must be empty; pre-funding is skipped because the imported
database is no longer fresh.

## Safety

- `[rpc]` remains opt-in and loopback-only for ordinary nodes; the devnet
  listener is loopback-only by construction and has no auth token. Do not
  expose it to untrusted networks.
- DEV mnemonic and a devnet transaction (`chain_id = 3`) are rejected by a
  testnet/mainnet-config node (`-32042`); verified in `tests/devnet_e2e.rs`.
- No secrets in `config.toml`; the dev mnemonic is source code, not a keystore.

## Docker

S4-res-P04 replaced the illustrative `tools/devnet/docker-compose.yml` with the
repository-root `docker-compose.yml` (multi-stage `Dockerfile`, non-root
runtime, RPC healthcheck, node + devnet + faucet + in-process explorer/indexer/
metrics). See `docs/ops/README.md` §4 for the profile and its smoke check.
`docker compose config --quiet` runs in CI; a live `docker compose up` smoke is
**not locally verified** (no Docker daemon on the dev host).
