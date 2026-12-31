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

## Multi-node P2P devnet (`--nodes N`, S5-acp-P02)

```bash
cargo strangecoin agent devnet --nodes 4 --agents 3 --fund 1000SC --out agents.jsonl
```

- `--nodes N` (`2..=10`) starts N **real** nodes in one process with a full
  Noise P2P mesh, an isolated RocksDB directory per node, deterministic
  Ed25519 identities (`NodeKeypair::from_seed([i; 32])`) and
  `Capability::AcpRelay` (forwarding) and `Capability::AcpRelayRecipient` (final-hop reception, BF-S5-012) enabled on every node. Default ports (loopback only):
  P2P `19081 + i`, RPC `18545 + i`. The command stays alive until Ctrl-C.
- Node 0 is the bootstrap peer, third-peer ACP relay and funder. It mines the
  deterministic prefund (10 × 1000 raw units), deploys `EscrowVault`, and
  exports a commitment-verified regtest snapshot (`devnet.scsnap`) that every
  other node imports before startup — so all nodes begin from an identical
  tip. Funding txs for agents are crafted at `timestamp = height × 1s` and
  announced over P2P; `MultiNodeDevnet::start` waits for tip convergence.
- Agents are assigned to non-funder nodes (`1 + index % (N - 1)`). JSONL adds
  `node`, `p2p_addr` and `relay_peers` while preserving every AI-P05 field.
- `--single` (or omitting `--nodes`) keeps the exact AI-P05 one-chain behavior
  and byte-identical JSONL output. Unknown flags fail closed.

**Troubleshooting:** if a port is in use, the command exits with
`cannot bind devnet P2P port <port>` before starting any node; stop the
conflicting listener or rerun (ports are not configurable via CLI flags in v1,
only injected in library/tests via `MultiNodeDevnetConfig`). If P2P tip
convergence fails, check that no firewall blocks loopback TCP in the
`19081..=19090` / `18545..=18554` ranges. Every run uses a fresh auto-removed
temp directory unless `MultiNodeDevnetConfig::data_dir` is provided.

**Honest FBPs (ADR-0028 Amendment H):**
- EntryPoint `0x08` does not dispatch `UserOperation.call_data`, so ACP `release`
  is still submitted by the deterministic node relayer (AI-P08), while a
  zero-balance agent's sponsorship uses the real `agent_sponsorTx` path with
  live quota/deposit/policy checks.
- The `agent_acpRelayPeers` RPC named in ADR-0034 §8 is not added here: the
  devnet exposes relay peers via JSONL `relay_peers` and
  `MultiNodeDevnet::send_acp_via_relay`; generic SDK peer discovery stays
  injectable (Stage 5+ residual).
- Final-hop reception does **not** require `[acp] relay_enabled`: receiving nodes advertise `Capability::AcpRelayRecipient` by default (BF-S5-012 / ADR-0034 Amendment A), while only forwarders need `[acp] relay_enabled` (`Capability::AcpRelay`). With a pre-BF-S5-012 relay peer, the recipient still needs relay mode enabled (old relays do not know bit `0x200`).
- Third-peer relay broadcast is best-effort across all relay-capable peers;
  `ACP_SETTLE` (which mines an on-chain release) is delivered directly to the
  escrow destination node in the multi-node e2e so exactly one node mines the
  release, avoiding competing height-N blocks.
