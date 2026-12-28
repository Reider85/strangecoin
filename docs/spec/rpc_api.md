# Strangecoin JSON-RPC 2.0 API (`eth_*` + `sc_*`)
**Status:** Implemented (2026-12-01, `[S4-core-P01]` — deviations in §11)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P01
**Authoritative sources:** `analytics/ARCHITECT.md` §17, `analytics/ROADMAP.md` Этап 4
**Related specs:** [agent_integration.md](agent_integration.md), [mcp_server.md](mcp_server.md), [acp_messages.md](acp_messages.md)
**Spec index:** [README.md](README.md)
**Invariants enforced:** #23 (deterministic tool/RPC outputs), #10 (network id / chain id replay protection), #27 candidate (RPC write fail-closed)
**Threat vectors:** public JSON-RPC port (V-48/V-64 sponsor paymaster DoS — mitigated in S5-core-P06 via quota/rate/solvency floor), WS floods, rate-limit evasion
**Wire version:** JSON-RPC 2.0
**Spec version:** 1.0

---

## 1. Overview

`crates/strangecoin-api` exposes a production JSON-RPC 2.0 endpoint wired into
the node. It is a **read bridge over `BlockchainFacade` plus a relay for
already-signed transactions**: no consensus decision and no key material live
in the API layer. The node keeps all P2P/consensus behavior; the API only
translates JSON into facade calls and back. The single exception is the
devnet-only `sc_devnetMine` (S4-core-P04): a defaulted `ChainBackend` method
that stays `Unsupported` on every ordinary backend and is overridden only by
`sc devnet start` (regtest `chain_id = 3`, `devnet_enabled`); no consensus rule
is changed.

Architecture (strangler pattern, same split as `McpBackend`):

```
HTTP/WS transport (crates/strangecoin-api)
  → eth::dispatch / sc::dispatch (pure translation, no I/O)
    → ChainBackend trait
      → impl ChainBackend for BlockchainFacade (src/blockchain/rpc_backend.rs)
        → RocksDB indices (S3-P09), mempool, read_only VM path, EventBus
```

The `agent_*` methods (AI-P04's twelve plus `agent_estimateTaskCost` /
`agent_sponsorTx`) are served by a **separate** `AgentApiServer` listener
(loopback `:9002`, enabled by `[rpc] agent_enabled` on top of `[rpc] enabled`).
They are deliberately not mixed into this endpoint's **generic** dispatch:
the `eth_*`/`sc_*` permission matrix and timeout path stay unchanged. **AI-P09
exception:** the single write method `agent_acpSend` is also accepted here
(`:8545`) with a `Bearer` session token, so browser/Python agents can relay
signed ACP frames; it uses the same injected relay seam as `:9002`. See
`docs/spec/agent_integration.md` and ADR-0028 Amendment C/D for the live
semantics (height-based sessions, signer modes, indexer-backed activity).

## 2. Transport and framing

| Property | Value |
|----------|-------|
| Transport | **axum `=0.8.9` + hand-rolled JSON-RPC 2.0 dispatch** (`jsonrpsee` rejected: absent from workspace/lockfile; existing codec reuse) |
| HTTP | `POST /rpc` and `POST /` on `127.0.0.1:8545` (loopback only) |
| Health | `GET /health` — `{status, version, chainId}`, no timestamp |
| WebSocket | `/ws` on `127.0.0.1:8546`, `eth_subscribe`/`eth_unsubscribe` |
| Batch | JSON array, max 64 entries; order preserved; one rate-limit token per item |
| Version check | `jsonrpc` must equal `"2.0"`, else `-32602` |
| Shutdown | `axum::serve(...).with_graceful_shutdown` polling the node `AtomicBool` at 100 ms |

Requests without `params` are accepted as empty arrays. Responses always
carry exactly one of `result` or `error`.

## 3. Methods

### 3.1 `eth_*` reads

| Method | Parameters | Result / source |
|--------|-----------|-----------------|
| `eth_chainId` | — | `0x`-quantity of `chain_id()` (invariant #10) |
| `eth_blockNumber` | — | `0x`-quantity of `chain_info().tip_height` (never `chain_len()`) |
| `eth_gasPrice` | — | S5-core-P03: base fee from the tip header + median priority tip of that block (`0x0` until SCIP-3 activates) |
| `eth_maxPriorityFeePerGas` | — | median priority tip of the tip block (same fixed nearest-rank percentile as `eth_gasPrice`) |
| `eth_feeHistory` | `[blockCount, newestBlock, rewardPercentiles]` | deterministic `{oldestBlock, baseFeePerGas, gasUsedRatio, reward}` over ≤16 recent blocks; `gasUsedRatio` uses per-tx gas reservations (ADR-0039 FBP: historical receipts are not persisted), integer-formatted `"0.0000".."1.0000"` with `"1.0000"` on a full block (BF-S5-002); one row per height in `[oldestBlock..=newest]`, absent heights zero-padded (`"0x0"`, `"0.0000"`, `"0x0"` rewards) (BF-S5-003, parity with MCP `fee_history`) |
| `eth_getBalance` | `[address, tag]` | tip balance; historical tags → `-32044` (no archive) |
| `eth_getTransactionCount` | `[address, tag]` | confirmed nonce; mempool pending offsets are not included |
| `eth_getBlockByNumber` | `[tag, fullTx]` | block object; `null` if absent |
| `eth_getBlockByHash` | `[hash, fullTx]` | O(1) hash→height index (S3-P09); `null` if absent |
| `eth_getTransactionByHash` | `[txHash]` | O(1) txid index (S3-P09), then mempool; `null` if absent |
| `eth_getTransactionReceipt` | `[txHash]` | **tip-only** receipt (ADR-0024 has no receipts CF); `null` otherwise |
| `eth_getLogs` | `[filter]` | **tip-only** logs filtered by address/topics/fromBlock/toBlock |
| `eth_call` | `[callObject, tag]` | `read_only::read_only_call` (shared with MCP and wallet); historical tags → `-32044` |
| `eth_getCode` | `[address]` | deployed WASM code as `0x`-hex (extension for explorer) |
| `eth_getStorageAt` | `[address, slot]` | 32-byte slot word, zero-left-padded for short values; `null` if absent |
| `eth_getUserOperationByHash` | `[userOpHash]` | S5-core-P05: pending UserOp object from the isolated pool; `null` if absent. Pure pool-state read (no clock/RNG). |
| `eth_getUserOperationReceipt` | `[userOpHash]` | S5-core-P05: **tip-only** receipt of the EntryPoint bundle carrying the op hash; `null` otherwise (ADR-0024 has no receipts CF — no fabricated logs/gas) |

### 3.2 `eth_*` writes

| Method | Behavior |
|--------|----------|
| `eth_sendRawTransaction` | Hex **canonical signed bytes** (`serialize_transaction_signed`), ≤64 KiB → `deserialize_transaction_signed` → `apply_tx` (signature, nonce, chain id, balance, RBF validated fail-closed). Returns the `0x` txid. Invalids are typed errors, never silent drops. |
| `eth_sendTransaction` | Always `-32040 SigningNotSupported`: the node has no wallet keys; sign offline (SDK/CLI) and use `eth_sendRawTransaction`. |
| `eth_sendUserOperation` | S5-core-P05, ADR-0041/SCIP-0006: `[userOp]` object with typed hex/quantity fields (`sender, nonce, initCode, callData, validationGasLimit, executionGasLimit, maxFeePerGas, maxPriorityFeePerGas, paymasterAndData, signature`) → `0x` `user_op_hash`. Admitted to the **separate** UserOp pool (fee floor, paymaster solvency #33, `MAX_PENDING_USEROPS`, RBF by tip); `-32044` while `[aa] bundler_enabled = false` or before SCIP-6 activation, `-32042` for pool/insolvency rejects, `-32602` for a malformed object. |

There is no RLP / EIP-2718 envelope: Strangecoin's canonical codec is the raw
transaction format (same bytes the MCP `submit_tx` tool accepts).

### 3.3 `sc_*`

| Method | Result |
|--------|--------|
| `sc_getTip` | `{height, hash, chainId, stateRoot, transactionsRoot}` or `null` |
| `sc_getValidatorSet` | S5-core-P07, ADR-0042/SCIP-0007: `{pos_active:false, scip_id:7, activated, activation_height, validators:[{validator, amount}]}` — real state-root-committed deposits (`stake/<validator>`), but PoS is explicitly **not** active (Stage 7); never fabricated. `-32043` on backends without staking state. Byte-identical (BTreeMap-ordered). |
| `sc_getDeposit` | S5-core-P07: `[validator]` → `{validator, amount, deposited}` — one recorded deposit or an honest `deposited:false, amount:"0x0"`; `-32602` for a missing/oversized address. |
| `sc_getMempool` | transactions sorted by `(sender, nonce, txid)`; merges persisted CF and in-memory pool (write-behind) |
| `sc_getWitness` | `[height \| "latest"]` → `{height, formatVersion:1, witness:"0x…"}` via `build_witness_for_block` |
| `sc_devnetMine` | S4-core-P04, devnet only: `[hex count]` (default 1, 1..=10000) → `{from, to, count, hashes:[…]}` via injected-timestamp `craft_block_at`; `-32044` on any ordinary node |
| `sc_getScipStatus` | S5-core-P01, ADR-0037: `[hex scip_id]` → `{scipId, windowIndex, startHeight, endHeight, supportWork, totalWork, supportBps, thresholdBps, activated, activationHeight, consensusVersion}`. Current 2016-block window tally is work-weighted; `activated`/height come from the persisted registry. `-32043` when the id is not tracked, `-32602` for missing/oversized ids. Byte-identical on repeated calls (BTreeMap-ordered object). |
| `sc_getEmissionInfo` | S5-core-P02, ADR-0038: `[height \| "latest"]` (default `latest`) → `{activationHeight, blockReward, height, phase, tailRateDen, tailRateNum, totalSupply}`. `phase` = `initial` or `tail`; reward is the pure core forecast with the SCIP-4 activation gate (registry-derived height, no clock). `-32043` when emission info is unavailable, `-32602` for a malformed height. Byte-identical on repeated calls (BTreeMap-ordered object). |
| `sc_sendSealedTransaction` | S5-core-P04, ADR-0040/SCIP-0005: `[hex canonical signed Transaction::Sealed bytes]` → ciphertext commitment `"0x…"` (`blake3(ciphertext \|\| salt)`). Pre-decryption validation only (size caps, ciphertext-txid dedup/replay, fee floor, chain id); signature/nonce/balance are revealed later. `-32044` while `[mempool] encrypted_mode = false`; `-32041` malformed envelope; `-32602` non-hex; `-32042` duplicate/included/replay, pool full or fee bid below base fee. |
| `sc_getSealedTransaction` | S5-core-P04: `[hex 32-byte ciphertext txid]` → `{sealedTxid, state, sealedHeight, revealHeight, gasUsed}` with `state` ∈ `pending_pool` / `reveal_queued` / `sealed_pending` / `revealed` / `sealed_invalid`. Chain/pool-derived only; `-32043` when unknown; byte-identical on repeated calls (BTreeMap-ordered object). |
| `sc_getUserOpPool` | S5-core-P05: pending UserOperations from the isolated pool, ordered by effective tip then `user_op_hash`; each entry `{hash, sender, nonce, initCode, callData, validationGasLimit, executionGasLimit, maxFeePerGas, maxPriorityFeePerGas, paymasterAndData, signature}`. Never includes plain transactions (candidate #32). |

### 3.3.1 `agent_acpSend` (AI-P09, both listeners)

`{"frame":"<hex of AcpEnvelope::encode_wire()>"}` with
`Authorization: Bearer <SessionToken>` →
`{status:"accepted", kind, sender_agent_id, escrow_txid}`. The exact bytes go
to the node's trusted `AcpHandler` (same signature/nonce/escrow/lifecycle
pipeline as direct P2P). Requires `[rpc] agent_enabled`; without a relay or
session the method fails closed (`-32049`/`-32048`).

### 3.4 `eth_subscribe` / `eth_unsubscribe` (WS)

Subscriptions: `newHeads` (`BlockApplied`), `logs` (tip receipts),
`pendingTransactions` (`TxAccepted`), `scipActivations` (S5-core-P01:
`{scipId, activationHeight}` emitted once per newly finalized activation,
height-keyed and deduplicated), `tailEmissionActivations` (S5-core-P02:
`{activationHeight}` from `NodeEvent::TailEmissionActivated`, emitted once at
the SCIP-4 activation height). Event source is the node `EventBus` via
`subscribe_async(64)` — **no polling and no blocking of consensus**.
Subscription ids are a per-connection counter (`0x1`, `0x2`, …), deterministic.
Notifications use `eth_subscription` params `{subscription, result}`.
A full outbound queue drops notifications (bounded backpressure) instead of
stalling the node; no placeholder data is synthesized.

## 4. Errors

| Code | Name | Meaning |
|------|------|---------|
| `-32601` | MethodNotFound | Unknown method (or an explicit honest stub) |
| `-32602` | InvalidParams | Bad JSON-RPC version, params, hex, hash length, batch size |
| `-32603` | Internal | Backend failure or request timeout |
| `-32040` | SigningNotSupported | `eth_sendTransaction` — node has no keys |
| `-32041` | InvalidTransaction | Decode/size failure of signed bytes |
| `-32042` | TransactionRejected | Mempool rejection (duplicate, nonce, chain id, balance, RBF) |
| `-32043` | NotFound | Missing witness/account |
| `-32044` | Unsupported | Historical state/log query requiring an indexer (S4-core-P07), or `sc_devnetMine` on a non-devnet node |
| `-32045` | RateLimited | Token bucket exhausted |
| `-32046` | TooManyConnections | Connection budget exhausted |
| `-32047` | Subscription | Subscription error (WS path) |
| `-32020` | QuotaExceeded | Sponsor request exceeds the per-agent/per-session paymaster quota (S5-core-P06, ADR-0032) |
| `-32021` | PaymasterInsolvent | Recorded paymaster deposit/gas floor does not cover the sponsored operation (candidate #33) |
| `-32022` | PolicyDenied | Sponsor policy rejected `agent_id`/`method`/`gas` or the unsigned payload |
| `-32048` | AgentSessionRequired | `agent_acpSend` without a valid bearer session |
| `-32049` | AcpRelayUnavailable | No local ACP handler injected (`[rpc] agent_enabled` off) |
| `-32050` | AcpRejected | Handler rejected the relayed envelope (signature/nonce/lifecycle/escrow) |
| `-32051` | AgentPermissionDenied | Session lacks `SubmitTransaction`/`ManageBatches` |

## 5. Limits and rate control

- Token bucket per client IP: burst `requests_per_minute / 6` (min 1) tokens,
  refill `requests_per_minute / 60` tokens/s, `max_keys = 10_000` (new keys
  fail closed when full). Time is injected in the pure path (`try_consume_at`);
  the wall clock is read only at the production edge.
- `max_connections`: a shared `tokio::sync::Semaphore` covers HTTP requests
  and WS sockets; an exhausted semaphore yields `-32046`.
- `max_batch_size = 64`; `request_timeout_ms` default 5000.
- `MAX_RAW_TX_BYTES = 65536` checked **before** decoding.

## 6. Determinism (invariant #23)

- No `SystemTime::now()` / `Instant::now()` / RNG in read paths. `/health` has
  no timestamp; outputs depend only on chain state and request bytes.
- Mempool, mempool CF iteration and log lists are sorted before emission;
  JSON object keys are `BTreeMap`-ordered by serde_json (no preserve_order).
- Repeating an `eth_*` read against unchanged state yields byte-identical JSON.
- Subscription ids are sequential per connection; event payloads carry only
  chain heights/hashes/logs.
- Devnet mining (S4-core-P04) derives every timestamp from block height
  (`height × 1s`) and crafts blocks without wall clock or RNG; the returned
  block hashes are byte-identical across fresh devnets with the same input.

## 7. Configuration `[rpc]`

```toml
[rpc]
enabled = false          # opt-in: no public port unless asked
http_port = 8545
ws_port = 8546
max_connections = 100
request_timeout_ms = 5000
requests_per_minute = 600
# AI-P06: separate agent_* listener (requires enabled = true)
agent_enabled = false
agent_port = 9002
agent_signer = "none"   # or "node_seed" (HKDF from keystore/node seed)
agent_batch_executor = ""  # deployed BatchExecutor address
agent_ttl_blocks = 3600     # height-based session/challenge TTL
# AI-P09: agent_acpSend is additionally served on :8545 when agent_enabled=true
```

`Config::validate` rejects zero/duplicate ports, zero limits, zero timeout,
an unknown `agent_signer` and a zero `agent_ttl_blocks` at load time. Loopback binding is deliberate; public exposure requires an
operator-controlled reverse proxy. `--headless` forces the headless loop even
when the `gui` feature is compiled in, so `cargo run --release -- --headless`
plus `[rpc] enabled = true` yields a pure headless RPC node.

## 8. Crate structure

```
crates/strangecoin-api/src/
├── acp_relay.rs   AcpRelay/AcpSessionGate seams + honest unavailable relay (AI-P09)
├── server.rs      JsonRpcServer, RpcState, HTTP/batch handlers, graceful shutdown
├── eth.rs         eth_* dispatch + canonical JSON result builders
├── sc.rs          sc_* dispatch
├── ws.rs          eth_subscribe/unsubscribe + EventBus → notifications
├── rate_limit.rs  deterministic token bucket (injected clock)
├── backend.rs     ChainBackend trait + MockChainBackend (ChainBackend side)
├── error.rs       RpcError (typed codes)
└── lib.rs         module wiring, MAX_RAW_TX_BYTES
src/blockchain/rpc_backend.rs   impl ChainBackend for BlockchainFacade
src/blockchain/acp_relay.rs     NodeAcpRelay + NodeAcpSessionGate over AcpHandler
```

## 9. Test plan

| File | Coverage |
|------|----------|
| `tests/rpc_eth_read.rs` | golden read responses, tip-only receipts/logs, determinism, batch, real-facade tip |
| `tests/rpc_send_raw.rs` | valid signed tx relay, malformed/oversize, `SigningNotSupported`, real-facade nonce/chain-id/replay |
| `tests/rpc_subscribe.rs` | live WS handshake against real listener; EventBus → `newHeads`/`pendingTransactions`; unsubscribe |
| `tests/rpc_rate_limit.rs` | per-IP bucket, connection budget, malformed payload |
| `fuzz/fuzz_targets/jsonrpc_decode.rs` | decoder + dispatch never panic; two states agree byte-for-byte |
| `tests/agent_acp_relay.rs` | direct/`:9002`/`:8545` parity with identical on-chain settlement; replay/tamper/oversize/missing-session typed rejects |

Coverage-guided fuzz runs live in `.github/workflows/nightly.yml` (12 targets,
1800 s each). This Windows host cannot run cargo-fuzz; locally only the
stub-harness type-check/zeroed-input run is available, and CI results are
**not locally verifiable** (FBP10 honesty rule).

## 10. Anti-goals

- No key storage, signing or `eth_sendTransaction` implementation in the node.
- No indexed historical logs/receipts — S4-core-P07 indexer will provide them.
- No multidimensional fees (EIP-7706) — Stage 6+ research; EIP-1559 base fee + burn/tip is live from S5-core-P03.
- No PoS validator set (Stage 7).
- No RLP/EIP-2718 raw transactions.
- No change to consensus rules, block format or storage schema.

## 11. Implementation notes / deviations (FBP)

1. **Transport:** `axum` + hand-rolled dispatch chosen over `jsonrpsee`; all
   transport/serialization deps pinned exactly (`=`) with versions taken from
   the existing `Cargo.lock` (no upgrades).
2. **Rate limit:** Stage 2 token-bucket algorithm re-implemented inside the API
   crate (with injected clock) instead of depending on `strangecoin-net` — the
   API layer must not pull Noise/DNSSEC/gossip into its dependency graph.
3. **Receipts/logs:** tip-only by ADR-0024; older transactions honestly return
   `null`/empty rather than fabricated EVM-shaped data.
4. **Historical `eth_call`/balance:** typed `-32044` instead of an unreliable
   answer.
5. **`eth_getBlockBy*`:** fields Strangecoin doesn't persist (`difficulty`,
   `totalDifficulty`, `logsBloom`, `miner`) are `null`; `gasLimit` uses the
   real `BLOCK_GAS_LIMIT`, `gasUsed` is available only for the tip.
6. **Wiring:** `src/main.rs` is a 4-line wrapper around `run_async()` in
   `src/lib.rs`; the RPC task, config and `--headless` flag are wired there.
7. **`requests_per_minute`, `eth_getCode`, `eth_getStorageAt`** are additive
   config/method surface (needed for bounded limits and explorer support).
8. **Loopback only:** no config key for a public bind address; an operator
   reverse proxy is the intended exposure path.
9. **AI-P09 dual listener:** `agent_acpSend` is exposed on both `:9002` and
   `:8545` by operator decision. The API crate still has no `strangecoin-net`
   dependency — a byte-level `AcpRelay` seam is injected by the node, and the
   same `AcpHandler` instance serves P2P and both RPC paths. Peer scoring is
   not applicable to the trusted local relay; the API per-session bucket
   carries V-44 enforcement. Codes `-32048..-32051` extended the documented
   range beyond the original `-32040..-32047`.
9. **Devnet write seam (S4-core-P04):** `ChainBackend::devnet_mine` is a
   defaulted method returning `Unsupported`; only the standalone
   `sc devnet start` process overrides it. The `sc_*` dispatch is unchanged
   apart from one new arm, and all existing envelope limits (rate, connection,
   timeout) apply. See `docs/spec/devnet.md` for the full FBP list.
