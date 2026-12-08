# Strangecoin operations runbook (S4-res-P04)

Scope: headless node + the Stage 4 listener ecosystem. All examples use
`network_id = 3` (regtest/devnet) unless stated otherwise. **Never** enable
`allow_grant_blocks` / `allow_zero_state_root` on mainnet.

## 1. Headless node (systemd)

Binaries: `strangecoin` (node), `sc` (CLI alias), `faucet` (standalone service).
A headless build does not need the desktop GUI:

```sh
cargo build --release --no-default-features \
  --features net,vm-wasm,ui,rpc,mcp,explorer,indexer,metrics,faucet \
  --bin strangecoin --bin sc --bin faucet
install -m 0755 target/release/{strangecoin,sc,faucet} /usr/local/bin/
install -m 0644 docs/ops/strangecoin.service /etc/systemd/system/
install -d -o strangecoin -g strangecoin /var/lib/strangecoin /etc/strangecoin
install -m 0644 docker/config/node.toml /etc/strangecoin/config.toml
systemctl daemon-reload
systemctl enable --now strangecoin
```

`--headless` is a runtime flag (the binary may still contain GUI code); it is
already set in the unit's `ExecStart`. Validate the unit before installing:

```sh
systemd-analyze verify docs/ops/strangecoin.service
```

**Verification status:** `systemd-analyze verify` runs in CI job
`ops-artifacts` on hosted Linux. It is **not verifiable** on the Windows
development host (no systemd) — FBP10.

## 2. Config profiles

All listeners bind `127.0.0.1` by construction — there is no bind-address key.
To expose a listener publicly, terminate TLS with a reverse proxy on the host
and keep the Strangecoin port loopback-only. Never put passwords or mnemonics
in `config.toml`.

| Profile | Table / flag | Default | Notes |
|---------|--------------|---------|-------|
| JSON-RPC + WS | `[rpc] enabled`, `http_port=8545`, `ws_port=8546` | off | `POST /rpc`, `GET /health`, WS `/ws`; batch ≤64 |
| Agent RPC | `[rpc] agent_enabled`, `agent_port=9002`, `agent_signer="node_seed"` | off | 14 `agent_*` methods, height-based TTL |
| Explorer REST | `[explorer] enabled`, `http_port=8547` | off | needs `--features explorer`; `GET /health` |
| Indexer GraphQL | `[indexer] enabled`, `http_port=8550`, `path` | off | needs `--features indexer`; **must differ** from `storage.path`; `INDEXER_FORMAT_VERSION=2` |
| Prometheus | `[metrics] enabled`, `port=9595` | off | `GET /metrics`; honest `*_available=0` markers |
| MCP SSE | `[mcp] enabled`, `transport="http-sse"`, `http_listen="127.0.0.1:9001"` | off | stdio is a separate `--mcp-stdio` process and needs exclusive storage |
| Pruning | `[pruning] enabled/retention_blocks/sweep_every_blocks`, `[node] mode="full"\|"archival"` | full | height-based only; archival skips the sweep |

Full worked profile: `docker/config/node.toml`. Config discovery: `--config
<path>` first, then `<exe_dir>/config.toml`; a leftover top-level `node_mode`
or `storage.engine` key is ignored with a warning (use `[node] mode` instead).

## 3. Log rotation

`tracing` writes JSON-ish structured lines to stderr; with the unit above they
land in journald. Cap retention centrally in `/etc/systemd/journald.conf`:

```ini
[Journal]
SystemMaxUse=2G
MaxRetentionSec=4week
```

Then `journalctl -u strangecoin -f --output=json` for structured inspection.
If an operator redirects stdout to a file instead, rotate with `logrotate`
(weekly, `rotate 4`, `compress`, `copytruncate`) — the node has no internal
log rotation and never writes log files itself.

## 4. Docker compose profile (Stage 4 ecosystem)

Linux only (host networking is required because every listener is
loopback-only). Full build includes the RocksDB C++ toolchain (~30–40 min
cold); the `smoke` service is opt-in by profile:

```sh
cp docker/.env.example docker/.env   # DEVNET-ONLY mnemonic/password
docker compose up --build -d
docker compose run --rm smoke        # RPC + explorer + indexer + metrics + faucet
```

Services: `node` (RPC/WS + explorer + indexer + metrics + MCP/agent listeners),
`devnet` (`sc devnet start`, RPC 18545 / WS 18546), `faucet` (`POST /fund`,
`GET /status` on 18548). **Verification status:** `docker compose config --quiet`
runs in CI; a live `docker compose up` smoke is **not verifiable** on the
Windows development host (no Docker daemon) — FBP10.

## 5. Upgrades and the legacy LevelDB guard

The LevelDB migration window is closed in 4.0.0. If an unconverted
`<exe_dir>/blockchain_db_{port}` directory exists, the node refuses to start:
convert it with **v3.0.x tooling before upgrading**. The 4.0.0 repository no
longer ships a converter; the directory is left untouched on failure. Do not
delete it — keep it as the rollback source.

Upgrade flow: stop the service, back up `storage.path` and `[indexer] path`,
install new binaries, `systemctl daemon-reload`, restart, then check
`GET /health`, tip height and `GET /metrics`.

## 6. Release dry-run

See `docs/ops/release.md`. Live dispatch, cosign signature verification and
SLSA provenance checks are CI-only and are **not** locally verifiable on the
development host.
