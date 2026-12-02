# Testnet faucet (`faucet`)

S4-core-P06 service. Full contract: `docs/spec/faucet.md`.
The Rust code lives in `src/faucet/`; `main.rs` here is the thin CLI entry point.

## Build

```sh
cargo build --bin faucet
```

## Local devnet walkthrough

```sh
# 1. start a regtest devnet (chain_id 3) with JSON-RPC on 8545
cargo run --bin sc -- devnet start --data-dir ./devnet/chain --rpc-port 8545 --ws-port 8546

# 2. create a dedicated hot wallet (DEVNET ONLY mnemonic below — never for funds)
export STRANGECOIN_FAUCET_PASSWORD='dev-password'
export STRANGECOIN_FAUCET_MNEMONIC='test test test test test test test test test test test junk'
cp tools/faucet/config.toml.example config.toml
# set keystore_path to the path printed by init-wallet
cargo run --bin faucet -- init-wallet --config config.toml

# 3. serve the REST API on loopback (captcha disabled — dev flag)
cargo run --bin faucet -- serve --config config.toml

# 4. fund three agent wallets (JSONL to stdout)
export STRANGECOIN_FAUCET_AGENT_MNEMONIC='test test test test test test test test test test test junk'
cargo run --bin faucet -- fund-agent --config config.toml --count 3 --amount 1 \
  --agents-dir ./data/faucet/agents
```

Funding a recipient: `POST /fund {"address":"rsc1...","captcha_token":""}` →
`{"txid":...}`. Second request from the same IP on the same UTC day → `429`
with `{"error":"rate_limited"}`. `GET /status` reports balance, limits and
capabilities. See `curl-examples.sh`.

## Production notes

- Testnet (chain_id 2) or regtest (3) only — mainnet config is rejected.
- The hot wallet is a separate HD keystore; its mnemonic and password are read
  from env vars named in the config, never from `config.toml`.
- `captcha_required = false` is an honest dev-only mode (startup warning).
  With captcha enabled, `captcha_verification_url` must be a loopback URL:
  terminate TLS at a reverse proxy; no plaintext provider token leaves host.
- The balance floor (`min_balance`) stops funding and emits a structured
  `tracing::error!` alert.
