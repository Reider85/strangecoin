# Strangecoin Developer SDK (`cargo-strangecoin`)
**Status:** Implemented (2026-12-01, `[S4-core-P03]` — deviations in §10)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P03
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
