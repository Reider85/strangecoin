# Strangecoin Testnet Faucet (`faucet`)

**Status:** Implemented (2026-12-02, `[S4-core-P06]`; BF-S4-P02 — trusted-proxy IP extraction + direct captcha endpoints — deviations in §6). S5-core-P06 (2026-12-19, ADR-0032) adds `fund-paymaster` on-chain deposits; deviations in §6 #8/#9.
**Implementation prompts:** `analytics/prompt-stage4.md` §S4-core-P06, `analytics/prompt-stage5.md` §S5-core-P06
**Related specs:** `devnet.md` (regtest target + §9 agent devnet), `rpc_api.md` (submit path), `sdk.md` (§11 AI-P05 agent SDK — external-agent consumer of `fund-agent` JSONL), `agent_integration.md` (sponsor flow)
**Spec version:** 1.1
**Invariants enforced:** #10 (chain_id replay), #23 (deterministic tool output)
**Wire surface:** REST over loopback HTTP (`POST /fund`, `GET /status`) + CLI (`fund-agent`, `fund-paymaster`)

## 1. Overview

```
faucet init-wallet ──► dedicated HD keystore (env mnemonic + env password)
                            │
faucet serve ───────────────┼──► POST /fund {address, captcha_token}
                            │       chain check → address check → captcha
                            │       → 1/IP/day + 1/address/day → balance floor
                            │       → sign → eth_sendRawTransaction → txid
                            └──► GET /status (balance, limits, flags)
faucet fund-agent --count N ──► N agent HD keystores + JSONL {agent_id,address,txid}
faucet fund-paymaster --agent A --amount N
                             └──► signed Call to paymaster (value = N)
                                  deposit(address,pubkey) calldata → txid JSONL
```

The faucet is an **ops service**: it is never started by the node process,
binds loopback only, and accepts testnet (chain_id 2) or regtest/devnet (3).
Mainnet (1) and unknown chain ids fail closed at config load and again at
every funded request (invariant #10).

## 2. Commands

| Command | Behavior |
|---------|----------|
| `init-wallet --config <path> [--mnemonic-env NAME]` | create the dedicated hot-wallet keystore; prints address/path on stderr |
| `serve --config <path>` | axum listener with `POST /fund`, `GET /status`, Ctrl-C shutdown |
| `fund-agent --config <path> --count N [--agents-dir D] [--amount N]` | fund N agent HD addresses, print one JSONL record per agent |
| `fund-paymaster --config <path> --agent <address> --amount N [--paymaster <address>]` | S5-core-P06: submit a value-bearing `Transaction::Call` to the paymaster contract; print one JSONL record `{agent,paymaster,amount,txid}` |
| `--help` | usage |

Manual `--key value` parsing with an explicit flag allowlist (no clap), same
house style as `sc devnet`. `count` is bounded to `1..=1000`. `fund-paymaster`
requires testnet/regtest (fail-closed via `FaucetConfig::validate()`), reads the
password from `password_env` only, derives its signature from the faucet's own
HD keystore (`HotWallet::call_with_nonce`) and never reads node keys or the
node's `config.toml`. `--amount` falls back to `paymaster_deposit_amount` when
omitted; `--paymaster` falls back to `paymaster_address`.

## 3. HTTP surface

| Route | Request | Success | Error body |
|-------|---------|---------|------------|
| `POST /fund` | `{"address":"<bech32>","captcha_token":"<token>"}` | `200 {"txid","address","amount","chain_id"}` | `{"error","message","retry_after_sec"}` |
| `GET /status` | — | `200 {"chain_id","node_chain_id","balance","min_balance","funds_available","requests_per_ip_per_day","requests_per_address_per_day","captcha_required","utc_day",...}` | same |

Stable error codes for S4-ui-P03: `rate_limited` (429 + `Retry-After`),
`captcha_failed` (400), `bad_proxy_headers` (400 — untrusted/malformed
`X-Forwarded-For`), `chain_mismatch` (400), `invalid_address` (400),
`wallet_low` (503), `upstream_unavailable` (503), `bad_config` (400).
`OPTIONS /fund` returns 204 with CORS headers for the allowed origins.

## 4. Configuration

Standalone `tools/faucet/config.toml` (not the node `config.toml`). Secrets are
**never** in the file:

| Key | Default | Meaning |
|-----|---------|---------|
| `listen_addr` | `127.0.0.1:8548` | loopback listener (validated) |
| `rpc_http` | `127.0.0.1:8545` | loopback node JSON-RPC peer |
| `chain_id` | `3` | 2 or 3 only; 1 / unknown rejected |
| `state_path`, `keystore_path` | required | limiter RocksDB + hot-wallet keystore |
| `derivation_path` | `m/44'/1234'/0'/0/0` | hot-wallet HD path |
| `amount_per_request`, `min_balance` | `1000`, `10000` | payout and balance-floor alert |
| `requests_per_ip_per_day`, `requests_per_address_per_day` | `1`, `1` | UTC-day quotas |
| `captcha_required` | `false` | honest dev flag (startup warning when off) |
| `captcha_provider` | `loopback` | `loopback` (dev) / `hcaptcha` / `turnstile` (direct HTTPS) |
| `captcha_verification_url`, `captcha_secret_env` | loopback URL + env name | verifier endpoint (loopback mode only) + secret env name |
| `password_env`, `mnemonic_env`, `agent_mnemonic_env` | env names | secret sources |
| `agent_keystore_dir`, `allowed_origins` | `./data/faucet/agents`, `[]` | CLI output dir, CORS |
| `trusted_proxy_headers` | `false` | BF-S4-P02: trust `X-Forwarded-For` from configured proxies |
| `trusted_proxy_cidrs` | `[]` | loopback-only CIDRs; required and validated when the flag is on |
| `paymaster_address` | `sc1paymaster` | S5-core-P06 (ADR-0032): default target for `fund-paymaster`; loose shape check (non-empty, ≤80 bytes, no whitespace, sc1/tsc1/rsc1 or 0x prefix) |
| `paymaster_deposit_amount` | `1000` | default deposit value (must be > 0); equals the `Call` value credited on-chain via `sc.value()` |

### Reverse-proxy deployment

The listener is loopback-only, so a TLS-terminating reverse proxy on the same
host is the only supported public exposure. With `trusted_proxy_headers=true`:

1. The TCP peer must fall inside one of `trusted_proxy_cidrs`; otherwise the
   request is rejected with `bad_proxy_headers` (no silent fallback to the
   proxy's loopback bucket).
2. `X-Forwarded-For` is read right-to-left: trusted hops are skipped and the
   first untrusted hop becomes the quota key. A missing header, malformed hop,
   all-trusted chain, or unknown TCP peer is fail-closed.
3. Only loopback ranges are accepted (`127.0.0.0/8`, `::1/128`); `0.0.0.0/0`
   and `::/0` are rejected because they would let any client spoof its IP.

Operator responsibility: the proxy must **overwrite** (not append to)
`X-Forwarded-For` for untrusted clients and must not be reachable from clients
that can set the header themselves. With the flag off, the TCP peer is used
exactly as before (the original S4-core-P06 behaviour).

For direct providers, `captcha_provider = "hcaptcha" | "turnstile"` posts
`{secret,response}` to the canonical `https://hcaptcha.com/siteverify` or
`https://challenges.cloudflare.com/turnstile/v0/siteverify` endpoint using a
pinned rustls + webpki-roots trust store (5 s timeout, 64 KiB response cap).
The loopback URL is then ignored; `captcha_verification_url` remains the dev
path where TLS termination belongs to the operator's proxy.

Rate-limit state lives in a dedicated RocksDB opened through
`strangecoin_storage::RocksDbEngine` (`Cf::Meta`, keys
`faucet/ip/<utc_day>/<ip>` and `faucet/addr/<utc_day>/<address>`, 8-byte BE
counters); quotas survive restart.

## 5. Determinism and isolation

- UTC day = `floor(injected_secs / 86400)`; every `try_consume_at` result is a
  pure function of `(ip, address, now_secs)` + persisted counters.
- **Wall clock is read only in the ops-service wrapper** (`system_clock()` in
  `system_clock`/`try_consume`); no consensus, core or VM path reads it. This
  is the explicit exception allowed by `analytics/prompt-stage4.md:350`.
- No RNG on the funding path: keys come from operator-supplied mnemonic +
  BIP-32 derivation; the node's `eth_sendRawTransaction` path is deterministic.
- `GET /status` is byte-identical across repeated calls against the same
  injected ledger/clock (tested).
- `fund-agent` output is deterministic: addresses derive from
  `DerivationPath::agent_root("agent-{i}")`, txids from the signed raw tx.
- `fund-paymaster` calldata is a pure function of the agent address:
  `paymaster_deposit_selector() || u32 LE address length || address bytes ||
  33-byte compressed pubkey` (decoded from the bech32 address). No wall clock,
  no RNG and no node-key material on this path; the deposit value is the `Call`
  value, which the WAT credits via `sc.value()` (value-bound). The JSONL record
  carries only the real RPC txid.

## 6. Fixed deviations (FBP)

1. **Two HTTP paths, no general HTTP client** — BF-S4-P02 adds a pinned
   rustls `=0.23.48` / tokio-rustls `=0.26.6` / webpki-roots `=0.26.11` path
   (ring crypto provider, no second C TLS backend, no `reqwest`). Direct
   hCaptcha/Turnstile calls are performed by this crate; `loopback` remains the
   documented dev mode. The real external HTTPS round-trip is not locally
   verified (no provider credentials/network e2e from the dev host); mock
   200/400 responses are covered through the injected transport seam.
2. **Rate-limit store = existing RocksDB backend** — the prompt allows RocksDB
   or sqlite; a separate RocksDB with a `faucet/` key prefix in `Cf::Meta`
   avoids a new C dependency and a schema/CF change (no ADR-0024 bump).
3. **`fund-agent` semantics** — the faucet owns a dedicated **agent mnemonic**
   (separate from the hot wallet), derives `agent-{i}` HD keystores under
   `--agents-dir`, and prints JSONL. This is the interface assumed by AI-P05's
   `cargo strangecoin agent devnet`; the prompt did not specify whose seed.
4. **No `sc faucet <address>` alias** — ARCHITECT.md §19 sketches that form;
   S4-core-P06 specifies a standalone `tools/faucet/` service + `fund-agent`,
   which is what ships here.
5. **`init-wallet` added** — needed to create the "separate mnemonic" keystore
   required by task 1 without ever putting a mnemonic in config.toml.
6. **Captcha runs before quota consumption** — a failed captcha does not burn
   the caller's daily quota; the consumed slot is recorded only after both
   captcha and address checks pass.
7. **Agent-batch nonces** — `fund-agent` allocates consecutive nonces from the
   hot wallet's confirmed nonce and assumes no other pending hot-wallet tx;
   the node RPC does not expose a pending-next-nonce method (`next_nonce`
   stays a `ChainBackend` seam), so concurrent use of the ops CLI and `/fund`
   from the same keystore can collide. Run agent funding as a separate op.
8. **Paymaster deposit nonces** — `fund-paymaster` uses the same
   confirmed-nonce + 1 rule as `/fund` (`HotWallet::fund_amount`) and the agent
   batch. The node RPC has no pending-nonce query, so running this command
   concurrently with `/fund` (or `fund-agent`) from the same hot-wallet keystore
   can produce an RBF collision / rejected nonce. Run it as a separate op and
   let the prior transaction be mined first. This is inherited from deviation
   #7, not a new nonce allocator.
9. **Deposit calldata length is u32 LE, not BE** — the task text sketches
   `u32 BE addr_len`, but `paymaster_wat()` reads the length with WASM
   `i32.load` at offset 4 (little-endian) and requires
   `len == 8 + addr_len + 33`. `encode_paymaster_deposit_data` matches the
   deployed reference contract (same convention as
   `strangecoin_core::escrow::encode_deposit`); a BE length would be rejected
   as absurd by the contract. The address cap (80) and the 33-byte compressed
   pubkey suffix are taken verbatim from the WAT.
10. **Loose paymaster address validation** — `paymaster_address` is checked
    for shape only (non-empty, ≤80 bytes, no whitespace, familiar HRP or `0x`
    prefix), not full bech32 checksum: devnet operators use placeholders such
    as the `sc1paymaster` default. The actual paymaster contract must be
    deployed and registered by the operator; the faucet does not verify code
    existence before submitting.

## 7. Verification evidence

- `src/faucet/{config,rate_limit,captcha,ledger,http,hot_wallet,agent,api,mod}.rs`:
  29 unit tests total — mainnet/unknown-chain rejection, loopback enforcement,
  captcha endpoint/secret, zero limits; UTC-day arithmetic, per-IP denial +
  reopen persistence, per-address independence, day rollover; honest dev flag,
  remote captcha success/failure, empty token; RPC/mock determinism, HTTP
  decoding, balance alert, agent JSONL, chain-mismatch/empty-wallet/429/status
  idempotence.
- `tests/faucet.rs`: 2 real-devnet + real-binary e2e tests — first `/fund` 200
  with mempool admission, second 429 `rate_limited`, `/status` 200 with chain 3;
  `fund-agent --count 3` → 3 JSONL records with agent keystores.
- BF-S4-P02 additions: trusted-proxy CIDR/header unit tests (`client_ip.rs`),
  `X-Forwarded-For` two-client quota e2e (`tests/faucet.rs`), direct-provider
  target mapping + injected 200/400 mock tests (`captcha.rs`), status 400 for
  spoofed headers (`api.rs`), config fail-closed tests.
- Verified locally with `cargo check --features faucet`,
  `cargo test --features faucet --test faucet`,
  `cargo test --features faucet --lib faucet`, clippy and rustfmt.
- Full `cargo test --workspace` was started but not completed locally: it
  triggered another cold `librocksdb-sys` C++ rebuild on this host (build lock
  + ~30 min cycle, AGENTS.md disk/timing budget); it was stopped in favour of
  the targeted final-code suites above. CI runs are not locally verified.
- BF-S4-P02: the full workspace rerun was not started — the disk preflight
  reported <40 GB free (abort floor; light prune freed ~0 GB because
  `incremental = false`). Authoritative local evidence is the chunked set:
  `cargo check --features faucet`, `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt -p strangecoin -- --check`, 41 lib tests and 3 real-binary e2e
  tests — all green. CI remains authoritative for the full workspace.
- S5-core-P06: `tests/faucet_paymaster.rs` — 5 green (byte-identical deposit
  calldata golden for `dev_account_address(0)`, mainnet/unknown-chain fail
  closed, loose paymaster address validation, JSONL record + raw-signed `Call`
  with `value = amount` / WAT calldata via `MockLedger`, chain/amount/address
  guards with zero submits). Locally verified with
  `cargo check -p strangecoin --features faucet` (green) and
  `cargo test -p strangecoin --features faucet --test faucet_paymaster`
  (5/5). No real binary or live node was started for this command; the RPC
  submit path is covered by the injected `MockLedger`.
