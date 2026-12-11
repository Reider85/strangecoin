# Agent devnet runbook (AI-P05)

One command, deterministic, DEVNET ONLY (chain id 3):

```bash
cargo strangecoin agent devnet --agents 5 --fund 1000SC --out agents.jsonl
```

Output is one JSON object per line:

```json
{"index":0,"agent_id":"agent-0","address":"rsc1...","acp_agent_id":"02...","txid":"..."}
```

- `--agents` is bounded to `1..=10` (one full funding per deterministic DEV
  account); `--fund` must be `1..=1000` raw units.
- Keys derive from the public DEVNET ONLY mnemonic via ADR-0028 paths;
  **never** use them on testnet/mainnet.
- `--fund` is a real crafted transfer from the dev account in the same chain;
  each `txid` is the canonical on-chain id, not a fabricated value.
- The chain is in-process and ephemeral (no RPC listener). For a persistent
  HTTP devnet use `sc devnet start` (`docs/spec/devnet.md`) — its 10 prefunded
  accounts are a separate, also deterministic set.
- ACP bootstrap = the `acp_agent_id` field (compressed secp256k1 pubkey). The
  SDK `AcpClient` builds signed ACP envelopes for these identities; delivery
  uses the agent's own Noise connection (Rust) or the AI-P09 relay RPC
  (TypeScript/Python).

Scope note: a multi-node P2P devnet is Stage 5+ research (BF-S4-P05,
ADR-0028 Amendment F, `analytics/BACKLOG.md` §5); N isolated RPC-only P04
nodes cannot share a chain, so this command bootstraps N agents on one chain.
