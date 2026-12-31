# ADR-0028: Strangecoin as Cryptocurrency for AI Agents

## Status

Accepted (2026-11-04 as Proposed by `AI-P01`; acceptance gate satisfied by the
land of `AI-P02` on 2026-11-18, confirmed 2026-12-04). Acceptance means the
account-model decisions are workable; it does not close the Stage 4 track.

**Amendment A (2026-12-01, S4-core-P02) — HD wallet implementation, pins and coin_type draft.** The option in Decision 2 is now implemented by `crates/strangecoin-wallet/` (HD layer only; full extraction of the legacy `src/wallet.rs` stays S4-res-P04):

- **Paths.** Operator wallet `m/44'/1234'/account'/change/address_index` (`change = 0` external, `1` internal); agent master `m/44'/1234'/<agent_id>'` where `agent_id` is a u31 derived deterministically as `SHA256(agent_id)[0..4] & 0x7fff_ffff` (numeric agent ids use their literal value); sub-agents `.../0/<sub_id>`, rotating session keys `.../1/<u31(SHA256(agent_id || "/session/" || session_id))>`. Watch-only derivation is supported from an xpub **only for non-hardened suffixes**; hardened children are rejected fail-closed. This closes the ARCHITECT §19.8 open question in favour of rotating session keys; the `blake3` `derive_session_subkey` in `crates/strangecoin-api/src/context.rs` remains an unwired design artifact.
- **coin_type `1234'` stays a placeholder.** No SLIP-44 registration has been merged; the draft request is `docs/SLIP44-registration.md`, and registration is an ops action outside the code track. The final number replaces `1234'` only through a later ADR amendment (and an explicit key-migration decision), never by silently changing derivation in a release.
- **Resolved exact pins** (FBP against the "version resolved in AI-P05" wording above and `AGENTS.md` → `bip32` "не добавлен"): `bip32 =0.5.3` (`k256` backend; 32-byte bridge into rust-secp256k1), `bip39 =2.2.2`, `sha2 =0.10.9`, `unicode-normalization =0.1.26`, `ledger-transport =0.11.0` + `ledger-transport-hid =0.11.0` (feature `ledger`, default-off). AI-P01 fixed the *decision* to pin; P02 resolves the versions because S4-core-P04 (devnet pre-funded keys) depends on HD and cannot wait for AI-P05. Pin-policy and Dependabot ignore entries land in the same commit.
- **Russian wordlist.** `bip39` has no official Russian list; the vendored `crates/strangecoin-wallet/wordlists/russian.txt` is the Trezor `python-mnemonic` community list (SHA-256 `6d2a988436ed390df3264d4bf52a3b9383d71f7d0f89aca80275ee1e96562f24`, 2048 unique NFD words). Input is NFKD-normalised before lookup, as BIP-39 requires. It is not an official BIP-39 language; wallets using it must be treated as a Strangecoin-local convention.
- **Secret hygiene.** Mnemonic entropy comes from OS RNG (explicit non-determinism exception for key material); derivation from the resulting seed is deterministic. Mnemonics are read from stdin only and never enter `config.toml`, `tracing`, `Debug` (redacted) or keystore JSON (only the AES-256-GCM/PBKDF2-encrypted seed is stored).
- **Ledger honesty.** The `ledger` feature implements APDU path encoding and signing through the real HID transport; CI tests use a mock `ApduTransport`. No physical device was available on the development host, so hardware compatibility is **not verified** and the APDU codes follow the common secp256k1/Ethereum-app convention (`CLA=E0`, `INS=02` get public key, `INS=08` sign hash).

**Amendment B (2026-12-04, AI-P05) — SDK language strategy, AcpClient transport,
and the AI-P08 gate deviation.**

- **TypeScript: `ts-rs =12.0.1`, dev-only codegen.** Shared wire types in
  `crates/strangecoin-sdk` derive `TS`; generated `.ts` files are committed under
  `sdk/typescript/src/generated/`. `npm install` / `npm test` need only Node.js —
  no Rust toolchain and no codegen step at install time. Rejected alternative:
  wasm-bindgen, which drags the wasm32 target into the consumer install path and
  adds a second ABI to keep in sync. The exact pin is recorded in AGENTS.md
  §Stage 4 Pin Policy with a Dependabot `ignore` entry; changing it after mainnet
  freeze requires SCIP + activation height.
- **Python: pure Python runtime, no `pyo3` in Stage 4.** `sdk/python/` is a pip
  package speaking JSON-RPC over HTTP/WS; LangChain / AutoGen / CrewAI wrappers
  import their framework lazily and return a typed "framework not installed"
  error rather than fabricating a tool. An optional Rust FFI path over
  `strangecoin-sdk` remains a Stage 5+ option; the КГ "works without Rust
  toolchain" is met by construction.
- **AcpClient transport.** Rust uses direct Noise P2P via `strangecoin-net`
  (`AcpEnvelope::sign` / `encode_wire` / `verify`). A browser or Python agent
  cannot open a Noise socket, so the relay mode needs an `agent_acpSend` node
  RPC, which is **not** in the Stage 4 surface (planned in AI-P09). Until then
  the TS/Python `acp_send` call returns a typed `AcpRelayUnavailable` error —
  no silent fallback, no fake delivery.
- **FBP — hard gate §3 #4 (`AI-P08` → `AI-P05`).** By explicit operator decision
  this prompt lands before AI-P08. Consequences, recorded honestly: production
  `EscrowSettlement` stays `NoopEscrowVault` and returns a typed "not wired until
  AI-P08" error; the Rust SDK's ACP helpers take a caller-supplied
  `EscrowSettlement`; the 3-agent e2e supplies an in-process adapter in the
  pattern of `ChainEscrowVault` from `tests/acp_messages.rs`, which submits real
  `Call` transactions and mines them, so both escrows genuinely move on-chain
  in the test. No fake success and no hardcoded balances. AI-P08 remains the
  separate hard gate for making settlement live in the production node; this
  amendment does not change ADR-0030 settlement semantics.
- **Sponsored tx** stays a typed `NotImplementedUntilStage5` stub (ADR-0032);
  the cookbook demonstrates a working batched tx instead.
- **SLIP-44** registration remains an ops action outside the code track;
   `docs/SLIP44-registration.md` stays Draft / "not submitted". No PR link is
   invented here (FBP08/FBP11 precedent).

**Gate closure (2026-12-05, [AI-P08]).** The FBP above is now closed: the
production node wires `RealEscrowVault` (ADR-0030 Amendment A), so the
`NoopEscrowVault` deferral no longer applies to the node. The historical
deviation stays recorded verbatim — the SDK still accepts caller-supplied
settlement adapters, and the 3-agent e2e keeps its explicit chain-backed
mock adapter (honesty rule).

**Amendment C (2026-12-04, AI-P06) — live `agent_*` semantics, height-based
sessions, signer modes and the honest stub boundary.** The 12 AI-P04 method
registrations plus two spec-named methods (`agent_estimateTaskCost`,
`agent_sponsorTx`) become a live service; no method returns fixture data.

- **Transport.** The live surface is a separate `AgentApiServer` listener
  (default loopback `:9002`), enabled by `[rpc] agent_enabled` on top of
  `[rpc] enabled`. It is deliberately NOT folded into the `eth_*`/`sc_*`
  `JsonRpcServer` dispatch: that keeps the existing permission matrix and
  request path unchanged, and gives agents an independently rate-limited
  endpoint. Both listeners share the node's shutdown flag. The `agent_*`
  permission matrix from AI-P04 is preserved verbatim; the transport adds
  session-token auth and per-session rate limiting on top.
- **Session handshake.** `agent_getSession` is a two-step flow inside one
  method name (no extra `agent_getChallenge` registration): step 1
  `{agent_pubkey}` issues a single-use challenge; step 2
  `{agent_pubkey, challenge_signature}` verifies a recoverable secp256k1
  signature over that challenge, consumes it, and opens the session. This
  is a deviation from spec §5.1's separate challenge method, chosen to keep
  the agreed 12+2 method set. Session/challenge records live in the node's
  RocksDB `meta` CF (`agent/session/<id>`, `agent/challenge/<id>`) with a
  canonical binary value (BE heights); **TTL is height-based** —
  `expires_at_height = tip_height + agent_ttl_blocks`, evaluated through an
  injected height edge (production reads the facade tip; tests substitute
  height). No wall clock enters TTL or any returned field.
- **Signer modes.** `[rpc] agent_signer` is `none` (default) or `node_seed`.
  `none` means the node holds no signing key for agents:
  `agent_signAndSubmitBatch` returns a typed signing-unavailable error
  **before** touching the chain. `node_seed` derives per-session secp256k1
  subkeys via `HKDF-SHA256(long_term_node_seed, info=b"agent_subkey_v1")`
  and the existing `derive_session_subkey` KDF; secrets are never read from
  or written to `config.toml` (they stay under `keystore/node/`). The
  operator-owned wallet and the agent session subkeys remain distinct key
  domains; `OperatorKeystore` / `AgentKeystore` compile-time split (Decision
  3) is still a design artifact — this amendment does not claim it landed.
- **Batch.** `agent_signAndSubmitBatch` builds one `BatchExecutor.execute`
  `Call` tx from the encoded entries, signs it with the session subkey,
  submits through the live facade, and reports derived txids
  `blake3(batch_tx‖index_be)` per spec §5.2. `agent_getBatchStatus` /
  `agent_getBatchReceipts` read persisted batch records plus real tx
  confirmation state; absent receipts are reported honestly (no tip-only
  fabrication). Empty `agent_batch_executor` is a typed configuration error.
- **Cost.** `agent_estimateTaskCost` is a real read-only VM dry-run through
  `AgentBackend::simulate_call` plus the ACP escrow formula from
  `docs/spec/agent_integration.md` §5.4 (deposit + settle = 2 on-chain txs).
  ADR-0030 defines no numeric gas constant and `FEE_SC_PER_GAS = 0` until
  Stage 5 EIP-1559 (ADR-0032), so `fee_sc`/`acp_escrow_cost_sc` are honestly
  zero-valued and labelled "fixed fees until Stage 5" — no invented price.
- **Activity and stubs.** `agent_getActivity` reads the S4-core-P07
  `ActivityIndex` supplied by `[indexer]`; without an index it returns a
  dedicated typed `IndexerUnavailable` error — never fixture rows. The
  response remains `{activities, total_count, has_more}` (the SDK's
  array-shaped parser is corrected instead). `agent_sponsorTx` and the
  AI-P04 sponsorship trio are typed `-32601` stubs referencing Stage 5
  paymaster (ADR-0032); their former literal sponsorship rows are deleted.

## Context

Strangecoin today (verified at HEAD post-Stage 2, tag `v2.0.0-stage2`) is a generic
Layer-1 cryptocurrency: PoW + secp256k1 EOA + bech32 + Sparse Merkle state root +
WASM VM (Stage 1.5) + Noise-authenticated P2P (Stage 2). The base layer treats
every account identically — there is no concept of "agent" versus "human" at the
consensus level.

Several forces are pulling Strangecoin toward an explicit AI-agent orientation:

1. **Market pull.** Model Context Protocol (MCP) and Agent Communication Protocol
   (ACP) frameworks have matured (2024-2025). LLM vendors (Anthropic, OpenAI,
   Google) and open-weight agent runtimes (LangChain, AutoGen, CrewAI) now expect
   a stable tool-calling surface and peer-to-peer agent messaging. Cryptocurrencies
   that ship native MCP/ACP support have a structural advantage for agent
   onboarding over those that require ad-hoc JSON-RPC wrapping per consumer.
2. **Stage 1.5 already delivers the prerequisites.** `wasmi` VM + EOAs + contract
   accounts + 13 host functions + JSON ABI means Strangecoin can express
   batched transactions, programmable policy wallets (multisig / session-key
   validators), and sponsored transactions (paymaster pattern) **as WASM
   contracts — without any consensus change**. The agent layer can be built
   entirely off the existing base layer.
3. **Stage 2 already delivers the transport.** Noise XX + ChaCha20-Poly1305
   peer-to-peer with peer scoring and rate limiting means agent-to-agent
   messaging (ACP) can ride the existing transport — no new crypto, no new
   network stack.
4. **Documentation gap.** The current `README.md` and `analytics/ARCHITECT.md`
   describe Strangecoin as a "production-grade Layer-1" with no first-class
   agent story. This makes agent-runtime consumers (LangChain, etc.) see
   Strangecoin as just another EVM-like chain — missing the structural
   differentiator.

The competing forces in tension:

- **Differentiation vs. compatibility.** Agent-native features (MCP, ACP) should
  differentiate Strangecoin, but the secp256k1 EOA + bech32 + JSON ABI surface
  must stay MetaMask/Ledger-compatible (per ADR-0001).
- **On-chain vs. off-chain.** Agent identity, reputation, and ACP message
  routing can be on-chain (consensus-breaking, gas-expensive) or off-chain
  (indexer-trusted, micropayment-friendly). The right boundary is non-obvious.
- **Stage 4 scope vs. Stage 5+.** Some agent features (full paymaster, full
  account abstraction, EIP-1559) belong in Stage 5; Stage 4 must ship a
  coherent subset that is useful on its own.

## Decision

**We will position Strangecoin as a cryptocurrency for AI agents, with the
following architectural commitments:**

1. **Agent identity = wallet identity.** An agent is a `secp256k1` EOA owned by
   an agent runtime (not by a human operator). No new account type, no on-chain
   agent registry. The consensus layer treats agents identically to human
   wallets — agent-ness is a property of how the key is used, not what the chain
   records. This preserves MetaMask/Ledger compatibility (ADR-0001) and avoids
   consensus changes.

2. **HD derivation for sub-agents and session keys.** Agents derive sub-keys
   via BIP-44 path `m/44'/1234'/<agent_id>'/0/<sub_id>` (sub-agents) and
   `m/44'/1234'/<agent_id>'/1/<session_id>` (rotating session keys with short
    TTL). `coin_type = 1234` is a placeholder; SLIP-44 registration is an ops
    action outside the code track (Amendment A, Amendment B — no PR is claimed).
    **Pin policy:** HD derivation goes through the `bip32` crate, pinned with
    `=` per the workspace pin policy. The concrete versions were resolved in
    S4-core-P02 (`bip32 =0.5.3`, `bip39 =2.2.2`, Amendment A), not in AI-P05;
    this ADR fixes the *decision* to pin, not the version.

3. **Key isolation: `OperatorKeystore` vs `AgentKeystore`.** The wallet trait is
   split into two non-overlapping types: `OperatorKeystore` (access to the
   node-operator's wallet, used for block production / fee collection / signing
   consensus messages) and `AgentKeystore` (access to agent keys, sandboxed).
   MCP handlers (`AI-P02`) and ACP handlers (`AI-P03`) have compile-time access
   only to `AgentKeystore` — never to `OperatorKeystore`. This is enforced via
   the Rust type system (separate types, no shared trait object that exposes
   both). Invariant #26 (ARCHITECT.md §19.5).

4. **Session-key pattern (optional).** An agent may derive a short-TTL session
   keypair, scoped to specific contracts / methods / max-value, signed by the
   master agent key. The session key is validated by an on-chain WASM policy
   wallet (Stage 1.5 contract). This pattern lets an agent delegate limited
   authority to a sub-process (e.g., a sandboxed tool runner) without exposing
   the master key.

5. **Batched transactions via WASM contract.** One signature, N contract calls
   — implemented as a WASM contract `BatchExecutor` that takes signed calldata
   batch and executes N internal `call`s. No consensus change. Surfaced in
   JSON-RPC as `agent_signAndSubmitBatch` (`AI-P04`) and in MCP as a helper
   that wraps `submit_tx` for the batch contract.

6. **Sponsored transactions (paymaster).** Stage 5 full impl; Stage 4 ships
   `agent_sponsorTx` as a stub returning `{"code": -32601, "message": "not
   implemented until Stage 5 paymaster"}`. Paymaster contract pattern (WASM
   contract pays gas for agent tx; agent signs intended action; paymaster
   signs sponsorship) is the design direction — deferred to Stage 5 + ADR-0032.

7. **Off-chain agent registry.** The Stage 4 indexer (`crates/strangecoin-indexer`)
   indexes agent activity (transfers, batched txs, ACP messages, sponsor txs)
   off-chain. The `agent_getActivity` JSON-RPC method (`AI-P04`) and the
   Agent Activity UI screen (`UI-P05`) read from the indexer. No on-chain
   registry — agents are anonymous EOAs, like any other; reputation is an
   off-chain concern (indexer, optional).

8. **Agent-native JSON-RPC namespace.** Stage 4 JSON-RPC surface extends with
   `agent_*` methods (alongside `eth_*` for Ethereum tooling interop and
   `sc_*` for Strangecoin-specific): `agent_getSession`,
   `agent_signAndSubmitBatch`, `agent_sponsorTx` (stub Stage 4),
   `agent_estimateTaskCost`, `agent_getActivity`. See `AI-P04` for details.

9. **MCP server as first-class LLM facade.** Stage 4 ships a Model Context
   Protocol server (`crates/strangecoin-mcp/`, ADR-0029, `AI-P02`) exposing
   chain state as MCP tools and resources. Any MCP-capable LLM (Claude, GPT,
   Gemini, open-weight via `mcp-cli`) reads blocks, queries balances, submits
   transactions, and subscribes to events without a custom plugin. MCP is a
   **parallel facade** to JSON-RPC — not a replacement.

10. **ACP (Agent Communication Protocol) over Noise.** Stage 4 ships a wire
    message family `ACP_NEGOTIATE` / `ACP_TASK` / `ACP_SETTLE` / `ACP_REVOKE`
    riding on the existing Noise-authenticated P2P transport (ADR-0020). Agents
    negotiate tasks, quote and pay for services, and settle micropayments
    peer-to-peer — without a centralized marketplace. Escrow references on-chain
    txid (verified via `StorageEngine::get_tx(txid)`, invariant #24). See
    ADR-0030, `AI-P03`.

11. **Professional UI replaces demo egui wallet.** Stage 4 ships a new crate
    `crates/strangecoin-ui/` (design system + component library + 5 screens)
    replacing the current `eframe`/`egui` demo wallet. The existing `src/gui/`
    becomes a thin launcher (strangler pattern, per ARCHITECT.md §10.5).
    Migration governed by ADR-0031. See `UI-P01`..`UI-P05`.

### Stage 4 scope boundary

**In Stage 4 (this ADR's actionable scope):** ADRs 0028..0031, MCP server
(AI-P02), ACP transport (AI-P03), `agent_*` JSON-RPC (AI-P04), agent SDK
Rust+TS+Python + devnet + faucet + multi-agent e2e (AI-P05), professional UI
5 screens (UI-P01..UI-P05).

**Deferred to Stage 5:** paymaster full impl, account abstraction protocol-level,
EIP-1559 fee market (Stage 4 `agent_estimateTaskCost` uses fixed gas price).

**Deferred to Stage 5+ research:** mobile UI (iOS/Android), multi-language SDK
(Go/Java/C++), wire ACP-over-gossip (relay via third peer), ZK-proofs for ACP
escrow, threshold encryption mempool.

**Never (anti-goals, ARCHITECT.md §19.7):** on-chain agent registry, custom
LLM-plugin protocol per vendor, ACP over plain TCP (without Noise), changing
EOA curve for agents, wallet-DRM / agent identity attestation.

**Amendment D (2026-12-05, AI-P09) — ACP relay closure and MCP catalog codegen.**
The `AcpClient` transport deferral in Amendment B is closed: the node exposes
`agent_acpSend` on both its agent listener (`:9002`) and the main JSON-RPC
listener (`:8545`, operator decision). The API crate never imports
`strangecoin-net`: a byte-level `AcpRelay` seam is injected by the node over
the *same* `AcpHandler` used by P2P loops, so signature, party, write-ahead
nonce (#25), escrow (#24) and AI-P08 lifecycle checks are identical; the
per-session API token bucket carries V-44 enforcement (peer scoring does not
apply to a trusted local node). Threat boundary: the relay node is owned and
trusted by the agent — third-peer gossip relay stays Stage 5+ research. The
Rust `AcpClient` also carries a client-side lifecycle mirror (heights only),
and TS/Python relay signed frames through their trusted node while failing
closed without a session. MCP tool/resource helpers in all three SDKs are now
generated from the `strangecoin-mcp` registry (ADR-0029 Amendment 14); actual
`mcp.json` snippets and framework recipes live in `docs/agents/cookbook.md`.

**Amendment E (2026-12-08, S4-res-P04) — full wallet extraction, migration-window
closure and ops packaging.** The deferral in Amendment A ("full extraction of the
legacy `src/wallet.rs` stays S4-res-P04") is closed:

- **End state.** All key-management code lives in `crates/strangecoin-wallet/`:
  the legacy EOA keystore (`Wallet`, `Keystore`, `get_password_from_env`) in a new
  `legacy` module, and the Ed25519 long-term node identity (`node_key_path`,
  `load_or_create_node_keypair`) in a new `node_identity` module. `src/wallet.rs`
  and `pub mod wallet` are deleted. The monolith, GUI adapter, MCP stdio path and
  integration tests import the crate directly (shim-free orchestration); the only
  compatibility bridge is `From<WalletError> for StrangecoinError` mapping to the
  historical `ConfigError(String)` variant, so existing operator-facing error
  text does not change.
- **Node identity dependency.** `node_identity` is feature-gated
  (`node-identity = ["dep:strangecoin-net"]`, default-off; the root enables it).
  This keeps ARCHITECT §9.1's rule intact — the wallet crate never depends on
  the `node` monolith; the optional edge to `strangecoin-net` exists only because
  `NodeKeypair` is defined there. The HD/EOA-only build stays `core`-only.
- **LevelDB migration window closed.** The dev-only reader
  (`tests/common/legacy_reader.rs`), the `migrate-leveldb` example, the
  `legacy-migrate` marker feature, its feature-gated tests and the write-side
  `src/storage/migrations.rs` are removed together with the `rusty-leveldb`
  dev-dependency. The node's fail-closed check on an unconverted
  `<exe_dir>/blockchain_db_{port}` directory **remains**; its message now points
  operators to v3.0.x tooling (the removed example must not be recommended).
  Its coverage is replaced by an ungated test that needs no LevelDB library.
- **Ops packaging.** A multi-stage, non-root `Dockerfile` with an RPC healthcheck,
  a `docker-compose.yml` profile for the Stage 4 ecosystem, a systemd unit and
  `docs/ops/` runbook are added. All Stage 4 listeners are loopback-only by
  design, so the container profile uses host networking with distinct ports per
  service; exposing any listener publicly requires an operator reverse proxy.
  A `dry_run` dispatch input for `release.yml` is added for a no-publish
  rehearsal of the sign job (BF-S3-P05 tail). Docker/systemd/release live checks
  are CI-only and **not verified** on the Windows development host (FBP10).

**Amendment F (2026-12-11, BF-S4-P05) — agent devnet scope reclassification and
the batched-tx cookbook path.** The AI-P05 acceptance line "одна команда → N нод
+ фанды + ACP-bootstrap" was closed by deviation in Stage 4: `cargo strangecoin
agent devnet` starts **one** in-process regtest chain and bootstraps N agent
identities on it (real crafted funding, deterministic DEVNET ONLY keys, JSONL
manifest). P04 devnet nodes are isolated RPC-only processes with no P2P, so N of
them cannot share a chain. The multi-node variant is now an explicit Stage 5+
research item (`analytics/BACKLOG.md` §5, "Multi-node P2P agent devnet in
CLI") — not claimed as delivered. Implementation notes for that future track:
N `Node`s with per-node storage/keystore/port isolation, node 0 as bootstrap
peer, a `AcpWire` adapter over a live Noise connection (Stage 4 ACP e2e calls
`AcpHandler::handle` in-process with synthetic node ids), and tip convergence
before escrow verification because settlement mines locally on the receiving
node. No consensus change and no config-key rename are implied by this
reclassification.

The cookbook promise in Amendment B ("the cookbook demonstrates a working
batched tx instead") is now backed by an executable scenario (b′):
`crates/strangecoin-sdk/examples/agent_cookbook.rs` deploys the shared
`BatchExecutor` WAT (`crates/strangecoin-vm-wasm/examples/batch_executor.rs`,
single source), encodes three `BatchEntry` values through `strangecoin_core::
batch::encode_execute`, submits one signed `Call` on the in-process devnet and
verifies the three recipient balances. This exercises the same codec/WAT path
as the node's `agent_signAndSubmitBatch`; the live RPC method itself (which
requires `[rpc] agent_signer = "node_seed"` and a deployed batch executor) is
covered by `tests/agent_rpc.rs` and by the env-gated TypeScript/Python cookbook
examples. Sponsored tx stays a typed Stage 5 stub (ADR-0032) — no fake
sponsorship.

**Amendment G (2026-12-12, BF-S4-P07) — honest response fields for the live
`agent_*` methods.** This extends Amendment C (the wire shape stays
`{activities, total_count, has_more}` and `{address, balance, pending,
pending_available, currency}`), closing the audit finding that two fields were
literal placeholders in otherwise live responses.

- **Pagination.** `agent_getActivity` clamps `limit` to `1..=100`, queries one
  extra row (`limit + 1`) and derives `has_more` from that probe; it never
  claims `false` when the index holds more matching rows. `total_count` comes
  from a new defaulted `ActivityIndex::count()` — `IndexerActivityClient`
  overrides it with the same filter as `activities()` over the indexed rows;
  backends without an override inherit the default wide-query count. No trait
  implementation breaks and the SDK parser is unchanged. Height filters and
  `(height desc, id asc)` ordering are untouched (V-21).
- **Pending balance.** `AgentBackend` gains a defaulted
  `pending_balance(address) -> Result<u64, BackendError>` returning
  `Unsupported` when the backend has no mempool view. `BlockchainFacade`
  overrides it with confirmed balance adjusted by mempool sends/receipts —
  the same formula as `McpBackend::pending_balance` (one u128/i128 accumulator,
  order-independent). The live response reports a real `pending` with
  `pending_available=true` on success; on `Unsupported` it reports
  `pending: null`, `pending_available=false` and the explicit marker
  `pending_note: "unsupported_until_stage_5"`. A fabricated `"0"` is never
  emitted as if it were a mempool reading. No config key, consensus rule or
  pinned dependency changes.
- **Verification honesty.** The `agent_rpc` e2e now runs in CI with
  `--features indexer`. The cookbook CI smoke executes the real Python/TypeScript
  examples (a) against an in-process JSON-RPC node via
  `STRANGECOIN_AGENT_RPC_URL` instead of a mock-transport script. The V-53
  fixture check is described as a literal blocklist in the threat models —
  production `methods.rs` legitimately uses `serde_json::json!`, so the check
  cannot be a blanket "no JSON literals in source" gate.

**Amendment H (2026-12-21, S5-acp-P02) — multi-node P2P agent devnet design and
fee-aware ACP.** This is the design elaboration of the Stage 5+ item recorded in
Amendment F and `analytics/BACKLOG.md` §5, committed **before** the code commit
per the Stage 5 amendment-first gate (`prompt-stage5.md` §3 #2). **Numbering
FBP:** `prompt-stage5.md` calls this deliverable "ADR-0028 Amendment F", but
letter F is already occupied by the BF-S4-P05 scope reclassification (above)
and G by BF-S4-P07; the design is therefore recorded as H rather than rewriting
an accepted amendment. No consensus rule, config key or pinned dependency is
changed by this amendment.

- **Topology.** `cargo strangecoin agent devnet --nodes N --agents M --fund SC
  [--out path]` starts N **real** nodes inside one tokio runtime (root
  `src/devnet_multi.rs`, orchestrator reusable by the CLI and by tests). Node 0
  is the deterministic bootstrap peer and funding node; every other node learns
  it before the ACP scenario starts. Each node has an isolated
  `StorageConfig.path` (temp directory per run), an Ed25519 identity derived
  from `NodeKeypair::from_seed([index; 32])` (no OS RNG at startup), a loopback
  P2P port `base + index`, and distinct loopback RPC/WS ports. Relay-capable
  nodes advertise `Capability::AcpRelay` and run with `[acp] relay_enabled`;
  the funder node carries the `[paymaster]` snapshot and deposit used by the
  sponsorship path. Ports are explicit parameters (injected in tests), never
  discovered from the wall clock.
- **Determinism.** Every crafted block uses `devnet_timestamp(height) =
  height × 1s` (ADR-0028 F / S4-core-P04 precedent, no wall clock or PoW loop).
  Node identities, agent keys, funding txids and JSONL records are pure
  functions of the public DEVNET ONLY mnemonic and the injected height/port
  inputs; two fresh runs produce byte-identical records and block hashes.
  ACP fee quotes and offer deadlines are absolute **heights**, not timestamps.
  Optional snapshot-start (`fork_from_snapshot`, commitment-verified) is the
  repeatability seam for long scenarios. Height-based tip convergence — not a
  sleep — gates escrow verification, because settlement mines on the receiving
  node (Amendment F note).
- **ACP bootstrap.** Agents are derived through `DerivationPath::agent_root`,
  assigned to nodes round-robin, and the JSONL manifest gains `node`,
  `p2p_addr` and `relay_peers` fields while retaining every AI-P05 field.
  Signed ACP envelopes travel over live Noise connections between real nodes;
  the third-peer path reuses the S5-acp-P01 relay codec (`0x1A`) and keeps the
  source signature intact. `--single` (and the no-flag default) preserves the
  existing one-in-process-chain behavior byte-for-byte; unknown flags fail
  closed.
- **Funding.** Node 0 owns the prefunded DEV accounts (10 × 1000 raw units)
  and funds each agent with a real crafted transfer; propagation to the other
  nodes is via ordinary P2P sync. No fabricated balance is ever printed.
- **Fee-aware ACP.** `agent_estimateTaskCost` becomes a deterministic quote:
  VM dry-run gas (`gas_units`/`gas_estimate`), EIP-1559 `base_fee` and
  `suggested_tip` from the committed tip (S5-core-P03), `escrow_cost` (the
  existing 2× reservation — FBP: not a deposit+settle dry-run; BF-S5-011
  surfaces `"escrow_cost_mode": "2x_empty_call_proxy"` in the
  `agent_estimateTaskCost` response so consumers cannot mistake the proxy for
  an exact estimate, while the ACP wire `AcpFeeQuote` stays unchanged), an optional
  read-only `sponsor_quote` from the paymaster policy snapshot (quota is **not**
  consumed by a quote), and `fee_quote.deadline_height` derived from injected
  height. Existing response keys stay for back-compatibility; the short names
  requested by `prompt-stage5.md` are aliases. `ACP_NEGOTIATE` may carry the
  same quote as an optional serde field with an absolute deadline height; the
  message tag and framing are unchanged, only the signed canonical JSON grows
  (pre-release breaking note in Changelog 5.0.0). BF-S5-006 closes the
   enforcement gap: `AcpHandler` rejects `tip_height > deadline_height` at
   NEGOTIATE/TASK admission with typed `QuoteExpired` + −0.1 peer score
   (`docs/spec/acp_messages.md` §5.1), so the deadline is a real offer expiry
   rather than advisory metadata.
- **Sponsored settlement (hybrid FBP).** The zero-balance agent runs a real
  S5-core-P06 `agent_sponsorTx` with live quota, deposit-floor and policy
  checks, and the same scenario settles the two ACP escrows. Today EntryPoint
  `0x08` validates but does **not** dispatch `UserOperation.call_data`, and
  validation requires account code for the sender, so a zero-balance EOA cannot
  execute `release` through a UserOp. v1 therefore keeps the AI-P08
  deterministic node relayer (`escrow_submitter_v1`) as the on-chain submitter
  of `encode_release`; the honest label is "sponsor-admitted UserOp +
  relayer-executed release". Full UserOp-driven settlement is AA-core work
  requiring its own ADR/SCIP and is out of scope here — no fake sponsorship is
  claimed.
- **Verification.** N-node tip convergence, a three-agent task chain across
  three nodes with two real escrows, the relay path and a sponsored settle are
  covered in a new root e2e test; the original in-process
  `tests/agents_three_party.rs` remains the fast path. Parity is asserted
  against MCP `estimate_fee` on the shared fee fields. CI-only checks (Node.js,
  fuzz, release assets) stay marked as locally unverified per FBP10.

## Consequences

### Positive

- **No consensus change.** All agent features are expressible on the existing
  Stage 0..3 base layer (WASM contracts + Noise transport + JSON-RPC).
- **MetaMask/Ledger compatibility preserved.** Agents use the same secp256k1
  curve and bech32 address format as human wallets.
- **MCP/ACP ride existing transport.** No new crypto, no new network stack —
  the Noise-XX handshake (ADR-0020) and ChaCha20-Poly1305 transport are reused.
- **SDK reuses existing wallet primitives.** The Stage 4 SDK (AI-P05) wraps the
  existing wallet module rather than reimplementing key management.
- **Differentiation.** Strangecoin becomes a credible "agent-native L1" without
  abandoning the EVM-ish tooling ecosystem.
- **Audit-ready.** All agent code lives in new crates (`strangecoin-mcp`,
  `strangecoin-sdk`, `strangecoin-ui`) with clear boundaries — easier to audit
  than bolted-on features inside existing crates.

### Negative

- **HD-derivation adds key-management complexity for agent runtimes.** Agents
  must correctly derive and rotate session keys; bugs here are security
  incidents. Mitigation: SDK (AI-P05) ships well-tested helpers; cookbook
  examples show canonical patterns.
- **Session-key WASM contract needs audit.** The `BatchExecutor` and
  session-key validator contracts are Stage 1.5 WASM code — they must be
  audited (Stage 6 external audit covers this).
- **Off-chain indexer becomes trust-source for agent reputation.** Stage 4
  indexer is run by node operators; reputation is their call. Mitigation:
  multiple indexers can be run; agents can query several; on-chain txid is
  always the ground truth (ACP escrow verification #24).
- **Stage 4 scope grows.** Adding MCP + ACP + agent SDK + professional UI to
  Stage 4 (alongside the original SDK/devnet/indexer/explorer/faucet/JSON-RPC
  eth_*) is a large body of work. Mitigation: extension prompts AI-P## / UI-P##
  are gated (§8.3) and can slip to Stage 4.x if needed without blocking
  Stage 4 core.
- **More attack surface.** MCP server (V-43), ACP transport (V-44, V-45), agent
  key handling (V-46), UI accessibility (V-47), sponsor paymaster (V-48) are
  new threat vectors (ARCHITECT.md §19.6). Mitigation: each has documented
  mitigations and is regression-tested.

### Neutral

- **Agent reputation is out of scope.** Strangecoin ships the primitives
  (on-chain tx history, ACP message log via indexer); reputation systems
  (off-chain scoring, attestation services) are third-party concerns.
- **Indexer can be swapped.** The `agent_getActivity` JSON-RPC method delegates
  to whatever indexer the node operator runs; the spec does not mandate a
  specific indexer implementation.

## Alternatives

### Alternative 1: On-chain agent registry

- **Pros:** Public, verifiable agent directory; reputation can be on-chain.
- **Cons:** Consensus-breaking (new account type); gas cost per registry
  operation; privacy loss (agents cannot be anonymous EOAs); significant scope
  creep.
- **Why not chosen:** Anti-goal (ARCHITECT.md §19.7). Agent = any EOA is a
  stronger primitive — agents that want a public directory can build one
  off-chain (indexer).

### Alternative 2: Custom LLM-plugin protocol per vendor

- **Pros:** Tight integration with each LLM vendor's idioms.
- **Cons:** Lock-in; N protocols to maintain; loses ecosystem interop.
- **Why not chosen:** Anti-goal (§19.7). MCP is the emerging open standard;
  one implementation serves all MCP-capable LLMs.

### Alternative 3: Separate agent L2 / sidechain

- **Pros:** Agent features can be consensus-breaking on the L2 without
  affecting L1.
- **Cons:** Bridge risk (L1↔L2 asset transfer); fragmentation of liquidity;
  additional protocol complexity; Stage 6+ research scope.
- **Why not chosen:** Stage 4 should ship on L1 to maximize adoption. L2 is
  a Stage 6+ research item, not a Stage 4 deliverable.

### Alternative 4: Account Abstraction at protocol level (Stage 5)

- **Pros:** Cleanest paymaster / session-key / policy-wallet story; no need for
  WASM contract wrappers.
- **Cons:** Consensus-breaking; significant protocol complexity; not Stage 4
  scope.
- **Why not chosen:** Stage 4 ships batched tx via WASM contract (sufficient
  for most agent use cases). AA protocol-level is Stage 5 (`SCIP-0002`).

## Related

- [ADR-0001](0001-secp256k1-vs-ed25519.md) — secp256k1 for EOA (preserved; agents use same curve)
- [ADR-0008](0008-rocksdb-plan.md) — storage migration (Stage 3 prerequisite for indexer performance)
- [ADR-0020](0020-noise-protocol-framework.md) — Noise transport (reused for ACP)
- [ADR-0022](0022-peer-scoring-algorithm.md) — peer scoring (extended for ACP violations)
- [ADR-0027](0027-license-change-to-apache-2.0.md) — Apache-2.0 license
- [ADR-0029](0029-mcp-server.md) — MCP server design (AI-P02)
- [ADR-0030](0030-acp-agent-communication-protocol.md) — ACP design (AI-P03)
- [ADR-0031](0031-professional-ui-replacement.md) — Professional UI (UI-P01)
- [ARCHITECT.md §19](../../analytics/ARCHITECT.md) — AI Agent orientation (principles, context diagram, invariants #23..#27, threat vectors V-43..V-48, anti-goals, open questions)
- [ROADMAP.md §«Этап 4»](../../analytics/ROADMAP.md) — Stage 4 (extended with AI/MCP/ACP/UI tasks)
- [prompt-stage3.md §8..§14](../../analytics/prompt-stage3.md) — Extension prompts AI-P01..AI-P05, UI-P01..UI-P05
- [BACKLOG.md](../../analytics/BACKLOG.md) — Cross-stage backlog (AI/UI work items)
- [docs/spec/agent_integration.md](../spec/agent_integration.md) — Agent integration spec
- [Model Context Protocol](https://modelcontextprotocol.io) — MCP standard (spec version 2024-11-05)
- [SLIP-44](https://github.com/satoshilabs/slips/blob/master/slip-0044.md) — BIP-44 coin_type registry (placeholder 1234; registration is an unsubmitted ops action — Amendments A/B)
