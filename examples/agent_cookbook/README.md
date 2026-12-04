# Agent cookbook (AI-P05)

All examples are **DEVNET ONLY** (chain id 3). No mainnet keys, no operator
key, no wall clock.

| Example | What it shows | How to run |
|---------|---------------|------------|
| `crates/strangecoin-sdk/examples/agent_cookbook.rs` | agent HD identity, rotating session key, direct funding, SDK-built ACP envelope | `cargo run -p strangecoin-sdk --example agent_cookbook` |
| `typescript/src/rpc.ts` + `typescript/tests/run.ts` | TypeScript JSON-RPC reads, canonical JSON, typed relay failure | `cd sdk/typescript && npm install && npm test` (Node.js only) |
| `python/tests/test_sdk.py` | pure-Python JSON-RPC, MCP/ACP typed stubs, lazy framework wrappers | `cd sdk/python && python -m unittest discover -s tests` |
| `tests/agents_three_party.rs` | A → B → C ACP chain, two on-chain escrows, verifier balance checks | `cargo test --test agents_three_party` |

## Honest scope

- **Sponsored tx**: Stage 5 paymaster (ADR-0032). The SDK returns
  `NotAvailable("agent_sponsorTx: Stage 5 paymaster")`; the examples use a
  direct transfer / batched transfer instead. No fake sponsorship.
- **ACP relay from TS/Python**: `agent_acpSend` is AI-P09. Until then the
  packages return `AcpRelayUnavailable` instead of silently dropping tasks.
- **Production escrow settlement**: `NoopEscrowVault` until AI-P08
  (ADR-0028 Amendment B). The e2e test uses a chain-backed test adapter that
  really mines `EscrowVault.release` calls.
- **SLIP-44 `coin_type = 1234`**: unsubmitted ops draft; no PR is claimed.
