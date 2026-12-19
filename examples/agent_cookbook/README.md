# Agent cookbook (AI-P05, AI-P09) — расширенная версия в `docs/agents/cookbook.md`

All examples are **DEVNET ONLY** (chain id 3). No mainnet keys, no operator
key, no wall clock.

| Example | What it shows | How to run |
|---------|---------------|------------|
| `crates/strangecoin-sdk/examples/agent_cookbook.rs` | agent HD identity, rotating session key, direct funding, batched 3-entry transfer (b′), SDK-built ACP envelope | `cargo run -p strangecoin-sdk --example agent_cookbook` |
| `typescript/src/rpc.ts` + `typescript/tests/run.ts` | TypeScript JSON-RPC reads, canonical JSON, typed relay failure | `cd sdk/typescript && npm install && npm test` (Node.js only) |
| `python/tests/test_sdk.py` | pure-Python JSON-RPC, MCP/ACP fail-closed seams, lazy framework wrappers, deterministic mock round-trips for batch and sponsor helpers | `cd sdk/python && python -m unittest discover -s tests` |
| `python/single_agent_on_chain_read.py`, `typescript/single_agent_on_chain_read.ts` | (a) real JSON-RPC chain/tip read against an in-process node | `cargo test --test cookbook_live_smoke` (CI, BF-S4-P07); URL injected via `STRANGECOIN_AGENT_RPC_URL`. TS leg CI-only (no Node.js on dev host; FBP) |
| `typescript/batched_transfer.ts`, `python/batched_transfer.py` | (b′) single-signer 3-entry batch through `agent_signAndSubmitBatch` | env-gated: `STRANGECOIN_AGENT_RPC_URL`, `STRANGECOIN_AGENT_SESSION_TOKEN`, 3 × `STRANGECOIN_BATCH_RECIPIENTS` (needs a session token + deployed executor, not CI) |
| `tests/agents_three_party.rs` | A → B → C ACP chain, two on-chain escrows, verifier balance checks | `cargo test --test agents_three_party` |

## Honest scope

- **Sponsored tx (S5-core-P06, ADR-0032)**: the SDK sponsor helpers
  (`AgentClient::sponsor_tx`, `RpcClient.sponsorTx` / `sponsor_tx`,
  `AcpClient.sponsored_tx`) call the live `agent_sponsorTx` RPC and return only
  the node's `{user_op_hash, sponsorship_id, status}`. `-32020/-32021/-32022`
  are typed paymaster failures; a genuine `-32601` stays `NotAvailable`, so no
  sponsorship is fabricated. The zero-balance-agent scenario is in
  `docs/agents/cookbook.md` §(d′); the live RPC/contract implementation belongs
  to the node side (`src/**`, `crates/strangecoin-api/**`), not these examples.
- **Batched transfer (b′) remains valid**: the Rust example runs the
  `core::batch` codec and the shared `BatchExecutor` WAT in-process; the
  env-gated TS/Python examples call the live `agent_signAndSubmitBatch` RPC
  (node_seed signer + deployed executor + session token required). Sponsorship
  does not replace it.
- **ACP relay from TS/Python (AI-P09)**: signed wire frames go through
  `agent_acpSend` on the agent's own trusted node (`:9002` and `:8545`);
  without an injected RPC/session token the clients still fail closed.
- **Production escrow settlement (AI-P08)**: `RealEscrowVault` releases or
  refunds on-chain and requires a `Success` receipt; `NoopEscrowVault` is
  test/fuzz-only. The e2e test also uses a chain-backed test adapter that
  really mines `EscrowVault.release` calls.
- **SLIP-44 `coin_type = 1234`**: unsubmitted ops draft; no PR is claimed.
