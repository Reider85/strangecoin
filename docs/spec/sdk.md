# Strangecoin Developer SDK (`cargo-strangecoin`)
**Status:** Implemented (2026-12-01, `[S4-core-P03]`; agent extension 2026-12-04,
`[AI-P05]` — deviations in §10 and §11.6)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P03 + §AI-P05
**Authoritative sources:** `analytics/ARCHITECT.md` §SDK/§15, `analytics/ROADMAP.md` Этап 4
**Related specs:** [rpc_api.md](rpc_api.md), [agent_integration.md](agent_integration.md)
**Spec index:** [README.md](README.md)
**Invariants enforced:** #23 (deterministic tool/RPC outputs), #10 (chain-id replay protection), #27 candidate (write fail-closed)
**Threat vectors:** local key material, substituted bytecode on `verify`, host without cargo-fuzz/wasm32
**Wire version:** JSON-RPC 2.0 (S4-core-P01), WAT via wasmi `=2.0.0`
**Spec version:** 1.0

---

## 1. Overview

`crates/strangecoin-sdk/` is the Rust core library behind `cargo strangecoin`.
It talks only to the S4-core-P01 JSON-RPC surface (read bridge + signed-tx
relay), keeps signing local, and never makes a consensus decision. The CLI in
`crates/strangecoin-cli/` is a separate package so `cargo install --path` does
not pull the node's GUI/MCP/UI features.

```
cargo-strangecoin → strangecoin-sdk → JSON-RPC (eth_* / sc_*, HTTP + WS)
                                  ↘ HD wallet (strangecoin-wallet)
                                  ↘ devnet_core → BlockchainFacade (in-process)
```

## 2. `RpcClient`

Async (`tokio`), HTTP `POST /rpc` with hand-rolled HTTP/1.1 framing
(`Content-Length` + chunked decoding) and WebSocket `/ws` via
`tokio-tungstenite =0.29.0`. No `reqwest` exists in the workspace, so none is
introduced (FBP-2). Typed errors preserve the RPC codes from
`docs/spec/rpc_api.md` §Error codes (`-32601..-32047`).

| Surface | Methods |
|---------|---------|
| `eth_*` reads (13) | `chain_id`, `block_number`, `gas_price`, `get_balance`, `get_transaction_count`, `get_block_by_number`, `get_block_by_hash`, `get_transaction_by_hash`, `get_transaction_receipt`, `get_logs`, `call_contract`, `get_code`, `get_storage_at` |
| `sc_*` reads (4) | `sc_get_tip`, `sc_get_validator_set`, `sc_get_mempool`, `sc_get_witness` |
| writes | `send_raw_transaction` (`eth_sendRawTransaction`); `eth_sendTransaction` is intentionally absent (node never signs) |
| WS | `subscribe(newHeads|logs|pendingTransactions)`, `RpcSubscription::next`, `RpcSubscription::close` |

`id` is a fixed per-request constant, subscriptions are sorted by arrival
order, and no wall clock or RNG enters a request.

## 3. Wallet and `Signer`

`Wallet` wraps `HdKeystore` from S4-core-P02 (`m/44'/1234'/...`, encrypted
PBKDF2+AES-GCM seed). The SDK reuses `strangecoin_wallet::Signer` instead of
inventing a second trait and adds `InMemorySigner` for deterministic tests.
Signing recipe is the canonical one: `blake3(serialize_transaction(tx))` →
secp256k1 recoverable ECDSA → 64-byte compact + recovery id. `Wallet` also
implements `Signer`, so `ContractFactory::deploy(&wallet, ...)` works directly.

## 4. `ContractFactory`

- `encode_constructor` / `encode_call` / `decode_call` — Stage 1.5 JSON ABI codec
  from `strangecoin-core::abi` (canonical 32-byte head/tail encoding, blake3
  selectors).
- `deploy` builds `Transaction::create_with`, signs locally, submits canonical
  signed bytes, cross-checks the returned txid and derives the contract address
  with `derive_contract_address(creator, nonce, chain_id)`.
- `call` submits a signed `CallTx`; `RpcClient::call_contract` is the read-only
  `eth_call` path.
- `verify` compares `eth_getCode` bytes with the local build and returns
  `VerifyReport { address, local_hash, onchain_hash, matched }`. There is no
  `code_hash` RPC method, so verification uses byte equality plus blake3
  digests (FBP-7). `local_hash != onchain_hash` is reported, never silently
  accepted.

## 5. ABI tooling

`contract_abi!` (`macro_rules!`) builds an `AbiDocument` from a declarative
function list; `sc_mutability!` maps mutability tokens. `generate_rust_client`
emits a deterministic Rust module (functions sorted by name, embedded canonical
JSON, `calldata` + per-function encode/decode wrappers) and `write_json_abi`
persists the document. A proc-macro crate was deliberately not added (FBP-4):
all primitives already live in `strangecoin-core::abi`, and no new dependency
or build step is needed.

The authoritative JSON shape is `format_version = "json-v1"` with separate
`functions` / `events` / `errors` arrays and type strings such as `uint64`
(`crates/strangecoin-core/src/abi/mod.rs`); the older `entries`/`u64` sketch in
ADR-0013 is not used.

## 6. `devnet_core` and CLI commands

`Devnet::new()` opens a fresh tempdir RocksDB chain at `chain_id = 3` and
pre-funds **10 deterministic accounts × 1000 SC** (`m/44'/1234'/<i>'/0/0`,
i = 0..9) from a hard-coded **DEVNET ONLY** mnemonic. Blocks are crafted with
an injected `timestamp = height × 1s` (`test_support::craft_block_at`). No
node, no socket, no wall clock: two runs produce identical addresses, heights
and gas. S4-core-P04 moved the shared primitives into `strangecoin::devnet_core`
(root crate) so the CLI and SDK use one implementation; `Devnet::mine(n)` and
`Devnet::fork_from_snapshot(path)` are the new public entry points.

| Command | Behavior |
|---------|----------|
| `new <name> [path]` | copies embedded `templates/contract/`, substitutes `{{name}}` |
| `test [path]` | deploys `contract.wat` into the in-process devnet and calls it; exit 0/1 |
| `deploy <network>` | resolves RPC/WS from `--rpc`/`--ws` or `[networks.<name>]` in `config.toml`; signs with the HD keystore and submits |
| `verify <address>` | compares local code with `eth_getCode`; exit 0 match / 2 mismatch |
| `fuzz <target>` | runs `cargo fuzz` when installed; exit 3 with an explicit message otherwise; `--soak` runs the deterministic ABI/host-boundary cases |

`devnet_core` was extracted in P03 (the dependency map allows P03 with P01
alone) and P04 extended it in place rather than adding a separate crate — a
new crate would cycle through `test_support::craft_block_at` (FBP-1 / P04 FBP 4).
The full node CLI (`sc devnet start|mine|fork`) is documented in
`docs/spec/devnet.md`; `RpcClient::sc_devnet_mine(blocks)` is the client-side
counterpart of `sc_devnetMine`.

## 7. Templates

`templates/contract/` ships `Cargo.toml`, `rust-toolchain.toml`, `src/lib.rs`
(ABI JSON + selector constants + minimal `abi!` macro), `contract.wat`,
`tests/contract.rs` and `README.md`. It has no workspace path dependencies, so
a generated project stands alone. The executable artifact on this host is WAT
run through wasmi; `wasm32-unknown-unknown` is documented but not installed
locally (FBP-5).

## 8. Determinism and honesty

- All decoded RPC values are pure functions of chain state; no timestamps,
  RNG or network jitter enter tool output.
- Generated projects and codegen output contain no timestamps.
- DEV mnemonic is explicitly marked and scoped to chain_id 3; it is never a
  mainnet/testnet key.
- `fuzz` never claims a coverage run it did not perform; missing tooling is a
  typed "not available" result with a distinct exit code.

## 9. Verification evidence

- `crates/strangecoin-sdk/tests/sdk_core.rs`: 6 tests (RPC read coverage, WS
  subscription, verify match/mismatch, ABI macro+codegen determinism,
  in-memory signature, devnet determinism).
- `crates/strangecoin-cli/tests/cli_subcommands.rs`: 3 tests (`new → test`
  without a node + byte-identical rerun, deterministic soak, verify exit 2).
- `tests/sdk_e2e.rs`: real node with `[rpc] enabled`, SDK deploy reaches the
  mempool, replay is rejected with `-32042`.
- `cargo check --workspace`, `cargo clippy --all-targets -- -D warnings` and
  `cargo fmt --all -- --check` are green. A full `cargo test --workspace` was
  started but **not completed locally**: on this Windows host it re-links ~45
  test binaries one by one (≈800 MB each) and would exhaust the disk budget;
  it was stopped in the link phase with no test failure observed. The three
  prompt-specific suites above all pass — recorded as an honest verification
  limitation, not claimed as a green workspace run.

## 10. Fixed deviations (FBP)

1. `devnet_core` lands in P03 (P04 still queued); root `test_support` gains a
   public `craft_block_at` because `commit_block` is `pub(crate)` and
   `craft_block_with` uses wall-clock `now_secs()`.
2. HTTP client is hand-rolled on tokio; no `reqwest` in the workspace.
3. Block timestamps for tooling are injected, satisfying V-21.
4. `macro_rules!` ABI generation instead of a proc-macro crate.
5. WAT template + honest `fuzz` wrapper: neither `wasm32-unknown-unknown` nor
   `cargo-fuzz` is installed on the development host; Rust→wasm32 binary
   compilation is therefore documented, not claimed as verified.
6. User-facing CLI output uses `println!` (same convention as
   `src/cli/wallet.rs`); SDK code uses no direct stdout writes.
7. `verify` uses `eth_getCode` + blake3 (no `code_hash` RPC method exists).
8. No new ADR: the Stage 4 prompt's ADR list does not include P03, and
   `docs/spec/rpc_api.md` records the same "no architecture ADR" precedent.

---

## 11. Agent SDK extension (`[AI-P05]`, ADR-0028 Amendment B)

### 11.1 Rust surface (`crates/strangecoin-sdk/`)

- `AgentWallet` — HD sub-agent paths `m/44'/1234'/SHA256(agent_id)'/0/<sub_id>`
  and rotating session keys `/1/<u31(SHA256(agent_id || "/session/" ||
  session_id))>`. Session ids come from a monotonic counter, never from a
  clock or RNG. Keys stay in the P02 HD keystore; the wallet never signs with
  the operator key (invariant #26).
- `McpClient<S>` — newline-delimited JSON-RPC over any `AsyncRead + AsyncWrite`
  (stdio/duplex) and `McpHttpClient` — Noise-XX session over
  `POST /mcp/handshake` plus encrypted `POST /mcp`, hand-rolled HTTP/1.1 (no
  `reqwest`). Every response envelope is verified with
  `strangecoin_mcp::signing::verify_envelope` (V-43); an optional `node_id`
  binding checks `node_id = blake3(signer)`. All 11 tools and 7 resources
  (7/4 baseline + 4/3 Stage 5 economy, ADR-0029 amendment 15) are reachable
  via `call`.
- `AcpClient` — signs/encodes/decodes the four ACP envelopes (`0x0E..=0x11`)
  using the P02 agent key, signing `blake3(escrow_id_bytes)` for release/refund;
  `AcpWire` is an injected byte pipe (direct P2P connection or test pair).
  AI-P09 adds `relay_send` (exact `encode_wire()` bytes via `agent_acpSend`,
  both listeners) and a client-side lifecycle mirror of AI-P08
   (`acp_lifecycle.rs`: Negotiated/Tasked/Settled/Revoked/Timeout, height-only).
   S5-acp-P01 / ADR-0034 adds third-peer relay mode: `AcpPeerDiscovery` supplies
   relay-capable peers (injected — the SDK has no P2P peer list), `AcpRelaySink`
   sends the canonical `0x1A` frame built by `encode_relay` with the source
   signature preserved, and `send_relayed` falls back to the own-node
   `agent_acpSend` bridge. With neither path available it returns typed
   `AcpRelayUnavailable` — never a fabricated delivery (best-effort: no ack).
   Settlement is **not** executed by the SDK: the node's `EscrowSettlement`

  (`RealEscrowVault` since AI-P08) owns release/refund.
- `AgentClient` — thin `agent_*` JSON-RPC wrapper. AI-P06 wires the live node
  listener; a method the node lacks maps to typed `NotAvailable`. S5-core-P06 /
  ADR-0032 makes the sponsor helpers live (`sponsor_tx`, `sponsor_transaction`,
  `get_sponsorships`, `revoke_sponsorship`): they call `agent_call` with one
  request object and return only the node's `{user_op_hash, sponsorship_id,
  status}`; `-32020/-32021/-32022` are typed paymaster errors.
- `RpcClient::call` is public so new RPC verbs do not require republishing the
  SDK; `RpcClient::call_with_bearer` (AI-P06) supplies the session token for
  write methods on the `agent_*` listener.

### 11.2 TypeScript package (`sdk/typescript/`)

`@strangecoin/sdk`, npm package with committed types generated by
`ts-rs =12.0.1` from `crates/strangecoin-sdk/src/agent_types.rs`
(`cargo run -p strangecoin-sdk --example agent_ts_codegen --features ts`).
`npm install` needs only Node.js — no Rust toolchain and no codegen step.
Runtime covers JSON-RPC (`fetch`), tool calls and typed relay failure. The MCP
transport is injected because pure TS cannot open a Noise-XX socket; without
one the client fails closed with kind `Mcp`. ACP relay mode uses
`agent_acpSend` through the agent's own node; without an injected
`RpcClient`/session token it still fails closed with `AcpRelayUnavailable`.
S5-core-P06 adds `RpcClient.sponsorTx` / `sponsorTransaction` /
`getSponsorships` / `revokeSponsorship` with typed `-32020/-32021/-32022`
errors and `NotAvailable` for a node without the surface. Typed tool/resource
helpers (11 tools + 7 resources after S5-mcp-P01) are generated from the MCP registry into
`sdk/typescript/src/generated/mcp_catalog.ts`. `npm test` remains CI-only on
this Windows host (no Node.js); the deterministic mock assertions in
`tests/run.ts` are not locally verified here.

### 11.3 Python package (`sdk/python/`)

Pure stdlib (`urllib`) pip package — works in LangChain/AutoGen/CrewAI without
a Rust toolchain; framework wrappers import lazily and report
`FrameworkNotInstalled` when absent. ACP uses `agent_acpSend` with a bearer
session. S5-core-P06 makes `RpcClient.sponsor_tx` and `AcpClient.sponsored_tx`
live `agent_sponsorTx` wrappers; typed paymaster errors and a deterministic
mock round-trip are covered in `sdk/python/tests/test_sdk.py` (locally
verified). Typed catalog is generated
into `strangecoin_sdk/generated/mcp_catalog.py`. Optional Rust FFI over `strangecoin-sdk` is a
Stage 5+ option, not required by any Stage 4 test.

### 11.4 Agent devnet

`cargo strangecoin agent devnet [--agents N] [--fund SC] [--out path]` starts
one deterministic in-process regtest chain, derives N agent keys from the
DEVNET ONLY mnemonic (ADR-0028 paths), funds each with a real crafted
transfer, and emits JSONL
`{index, agent_id, address, acp_agent_id, txid}`. See `docs/spec/devnet.md` §9.

### 11.5 Cookbook and e2e

The cookbook lives in `crates/strangecoin-sdk/examples/agent_cookbook.rs` (Rust)
and `examples/agent_cookbook/{typescript,python}/`; there is no `rust/`
subdirectory (BF-S4-P05 path correction). It holds the single-agent MCP read,
the executable batched-tx scenario (b′), the live zero-balance-agent sponsor
scenario (d′, S5-core-P06) and the three-party ACP code path. The live RPC and
paymaster contract belong to the node side (`src/**`,
`crates/strangecoin-api/**`), not the SDK examples. The root test
`tests/agents_three_party.rs::three_agent_acp_chain_settle` drives A → B → C
with two on-chain escrows using SDK-built envelopes and the chain-backed test
settlement adapter; final balances are read from the real facade.

### 11.6 Fixed deviations (AI-P05)

1. **Gate §3 #4 (AI-P08 → AI-P05) was consciously deferred** (operator
   decision, ADR-0028 Amendment B) and is now closed by `[AI-P08]`: the
   production node wires `RealEscrowVault` with real on-chain release/refund;
   the e2e keeps its explicitly mock-labelled `ChainEscrowVault` test adapter,
   which really mines release calls. No fake success.
2. **One chain, N agents (--single default) / N real P2P nodes (--nodes N)**:
   S4-core-P04 devnet nodes are isolated RPC-only processes, so the Stage-4
   default is one chain with N agent identities (BF-S4-P05, ADR-0028
   Amendment F). `S5-acp-P02` (ADR-0028 Amendment H) adds the opt-in
   `--nodes N` multi-node P2P mode over `src/devnet_multi.rs`; the old
   in-process test `tests/agents_three_party.rs` stays the fast path alongside
   `tests/agents_three_party_multinode.rs`.
3. TS generated types are committed; TS `npm test` is **not locally verified
   on this Windows host (no Node.js/npm installed)** — CI executes it
   (FBP11 precedent).
4. TypeScript and Python ACP helpers cannot sign/encrypt in a pure runtime:
   they produce canonical message shapes and relay frames signed by a Rust
   agent runtime; without an injected session they fail closed (AI-P09).
5. **MCP catalog codegen (AI-P09)**: a second example
   (`mcp_catalog_codegen`, feature `codegen`) emits Rust/TS/Python catalogs
   from `strangecoin_mcp::tools::names/schemas` + `resources::list`; the
   committed outputs are checked by
   `crates/strangecoin-sdk/tests/mcp_catalog_sync.rs`. The codegen example
   runs in CI with a regeneration-diff check (CI result not locally
   verifiable on this host).
7. Sponsored tx is **live** since S5-core-P06 / ADR-0032 (the earlier typed
   stub is superseded). The cookbook's (b′) batch scenario remains valid: a
   real three-entry batch through `core::batch` + the shared `BatchExecutor`
   WAT on the in-process devnet. The live `agent_signAndSubmitBatch` RPC needs
   `[rpc] agent_signer = "node_seed"` and a deployed executor; it is covered by
   `tests/agent_rpc.rs` and the env-gated TS/Python examples. Sponsor SDK tests
   use deterministic mock transports; the live sponsor RPC/contract is owned
   by the node prompts, not verified from this SDK host.
6. SLIP-44 `coin_type = 1234` remains an unsubmitted ops draft; no PR link is
   fabricated.
