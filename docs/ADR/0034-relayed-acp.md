# ADR-0034: Relayed ACP — third-peer gossip relay for signed ACP envelopes (V-65)

## Status

Accepted (2026-12-21) — `S5-acp-P01` (`analytics/prompt-stage5.md` §S5-acp-P01).
This ADR is committed **before** the code commit per the Stage 5 amendment-first
gate (§3 #2, BF-S4-P09). ADR-0030 (ACP wire + real EscrowVault settlement) and
ADR-0040 (sealed-envelope relay, wire-tag precedent) are prerequisites; no
consensus rule changes here (transport layer only).

**Amendment A (2026-12-31, BF-S5-012) — split `relay-forward` vs `relay-recipient`
capabilities.** Decision 3 conflated two roles in `Capability::AcpRelay = 0x100`:
forwarding relayed frames and receiving a final-hop frame (`hop_limit == 0`)
addressed to the local node. A recipient with `[acp] relay_enabled = false` was
therefore invisible to relay forwarding and dropped inbound `0x1A` frames at
the local capability gate (`crates/strangecoin-net/src/peer/connection_loop.rs`).
Amendment A keeps `AcpRelay = 0x100` as the opt-in **relay-forward** role and
adds `Capability::AcpRelayRecipient = 0x200` as the **relay-recipient** role:

- `AcpRelayRecipient` is advertised by default on every `net`-enabled node
  (receiving needs only the existing `AcpHandler::validate_relay_frame` source
  signature check, bounded dedup, path/hop caps, the `acp_relay` rate bucket
  and the full `handle()` nonce/settlement pipeline at the final hop). It does
  **not** authorize forwarding.
- Forwarding (`hop_limit > 0`) still requires `AcpRelay` both locally and on
  the selected peer. For the final hop (`hop_limit - 1 == 0`) a relay selects
  peers with `AcpRelay | AcpRelayRecipient`. Because HELLO negotiation is a
  bitwise AND, a relay forwarder must advertise both bits: otherwise a
  recipient-only peer would negotiate 0 and never be selected.
- Wire impact: HELLO stays 20 bytes (`u32` bitfield, bit `0x200` was free),
  `MIN_PROTO_VERSION` stays 2, tag `0x1A` and the relay frame codec are
  unchanged; no consensus/genesis change.
- Backward-compatibility FBP: a `v5.0.0` relay does not know bit `0x200`, so
  in mixed networks with an old relay the recipient still needs
  `[acp] relay_enabled = true`. Two upgraded nodes (new relay + recipient-only
  node) deliver final-hop frames without relay mode on the recipient.
- Threat V-65: default-on recipient capability widens inbound exposure to
  signed `0x1A` frames, but those remain bounded by the `acp_relay` bucket,
  pre-allocation length caps, signature verification before processing and
  existing `AcpRelayViolation` scoring; forwarding authority is unchanged.

**Numbering FBP:** ADR-0034 is a reserved BACKLOG §5 slot ("Wire ACP-over-gossip,
relay through third peer"). `analytics/ROADMAP.md` also reserves 0034 for the
Stage 6 K-framework WASM model; `analytics/prompt-stage5.md:34` explicitly
overrides with the Stage 2/3 renumbering precedent. ADR-0035 (ZK-ACP) keeps its
own reserved slot.

**Wire-tag FBP:** the prompt's "next free tag after `0x11`" is stale —
`0x12..=0x14` (snapshot), `0x15..=0x18` (witness v1+v2) and `0x19` (sealed tx)
are already assigned in `crates/strangecoin-net/src/protocol.rs`. This ADR
fixes **`MSG_ACP_RELAY = 0x1A`** as the first free tag; `KNOWN_TAGS` is the
single source of truth for the registry.

## Context

Stage 4 ships direct Noise P2P ACP plus `agent_acpSend`, a transport bridge
through the agent's *own trusted node* (AI-P09, `src/blockchain/acp_relay.rs`).
Agents behind NAT or without a direct Noise connection cannot negotiate: the
signed envelope has no transport route by itself. ADR-0030 §14 and
`docs/spec/acp_messages.md` §12 explicitly defer a third-peer gossip relay to
Stage 5+; this ADR closes that gap without weakening the existing authenticity
and replay rules.

The ACP signature (`crates/strangecoin-net/src/protocol/acp.rs:378-436`) covers
only `blake3(canonical_json({message, sender_agent_id}))` — it deliberately does
not bind a transport peer, a relay path or a wall-clock expiry. Consequently a
relay cannot be trusted for content authenticating, and path/hop abuse must be
handled by the *outer* wrapper and by peer scoring on the authenticated Noise
`NodeId` of the immediate sender.

## Decision

1. **Delivery semantics: best-effort broadcast.** No acknowledgement, no new
   response tag, no delivery guarantee; the relay forwards to every negotiated
   relay-capable peer (sorted by `NodeId`) except the origin and every peer
   already in the path. A recipient self-selects via the message's
   `agent_id_a` / `agent_id_b` fields (there is no `AgentId ↔ NodeId` mapping in
   the codebase, so a targeted route would require a new discovery protocol —
   deferred). The honest "no ack" property is documented in the spec; no
   fabricated success is emitted.

2. **Relay envelope** (new `crates/strangecoin-net/src/protocol/acp_relay.rs`,
   under the existing `acp` feature):
   `[tag 0x1A][u16 BE inner_len][inner AcpEnvelope canonical bytes][u8 path_len][NodeId path…][u8 hop_limit]`.
   The inner envelope is copied byte-for-byte and verified with the unchanged
   `AcpEnvelope::verify()` — **source signature preserved, never re-signed**.
   The decoder checks every length before allocation (invariant #16), caps the
   inner body at `MAX_ACP_ENVELOPE` (64 KiB) and the outer frame well below
   `MAX_MESSAGE_SIZE` (32 MiB), requires the declared lengths to match, and
   requires canonical re-encode equality (ADR-0040 `encrypted.rs` precedent).
   `MAX_ACP_RELAY_PATH = 3` bounds path memory; `hop_limit` default 3.

3. **Capability and activation (superseded for reception by Amendment A).**
   `Capability::AcpRelay = 0x100`; the enum's `#[repr(u8)]` becomes
   `#[repr(u32)]` (all eight u8 bits are occupied: `0x01..=0x80`). The HELLO
   wire layout stays 20 bytes and `MIN_PROTO_VERSION` stays 2 — unnegotiated
   peers simply never receive relay frames. Advertisement and forwarding are
   opt-in: `[acp] relay_enabled` (default `false`, config.toml + restart);
   tests inject the capability bit directly. This bounds the V-65 attack
   surface. Amendment A splits the receiving role into
   `Capability::AcpRelayRecipient = 0x200` (default on) while keeping
   `AcpRelay` as the opt-in forwarding role.

4. **Validation split — relay nodes never settle.** `AcpHandler` gains
   `validate_relay_frame(frame, origin_peer)`: wire decode → `AcpEnvelope::verify()`
   → basic party/tag shape check. It **does not** call `admit_nonce`,
   `verify_escrow`, lifecycle transitions, settlement or the activity sink.
   Only the final recipient runs the full unchanged `handle()` pipeline, so
   exactly one node charges the nonce window and submits the escrow tx.
   A supplied-but-invalid source signature is rejected at the first hop with
   peer scoring charged to the authenticated sender `NodeId` (never to the
   synthetic `blake3("acp-relay-v1"|sender)` peer of the own-node bridge).

5. **Replay / nonce invariant #25.** The nonce key remains
   `(sender_agent_id, counterparty)` from the signed inner message
   (`MetaNonceStore`, `acp_nonce:{sender}:{counterparty}`), independent of
   transport path. Replaying a captured envelope through a relay is rejected by
   the same `admit_nonce` on the final recipient as on the direct path (parity
   with AI-P03). A bounded per-node dedup set keyed by `blake3(relay frame)`
   suppresses duplicate arrivals from divergent paths (bounded, clear-on-
   overflow, following the GossipState cap pattern).

6. **Loop and hop abuse.** A `NodeId` already present in `relay_path` is a loop:
   drop and score the immediate sender. `hop_limit == 0` at an intermediate hop
   is a drop (no forwarding); the final recipient still processes the message
   at limit 0. Duplicate-path and hop-exceed frames never reach `handle()`.

7. **Rate limiting and scoring.** New `MessageType::AcpRelay` with its own
   `rate_limit_per_type.acp_relay` bucket (default capacity/refill fixed in
   `RateLimitConfig`), charged before parsing in `dispatch_frame`, isolated
   from the four direct ACP buckets and from plain gossip traffic. New scored
   class `AcpRelayViolation {ForgedSourceSig, LoopInPath, HopExceed}` routed
   through `PeerManager::record_acp_relay_violation` (ADR-0022 ladder: warn →
   temp ban → persistent ban); local misconfiguration stays unscored
   (`AcpHandler::scored` precedent). A relay flood cannot displace other
   traffic — asserted by a dedicated bucket test.

8. **SDK mode (v1 seam).** `AcpClient` gains an injected `AcpRelayRoute` /
   `AcpPeerDiscovery` seam and `send_via_relay`. Discovery is supplied by the
   caller — the SDK has no P2P peer list and must not fabricate peers. When no
   route is available the client falls back to the existing honest
   `relay_send`/`agent_acpSend` bridge; if that also fails it returns typed
   `SdkError::AcpRelayUnavailable`. Adding a dedicated `agent_acpRelayPeers`
   RPC is deferred to the multi-node devnet prompt (S5-acp-P02).

9. **Determinism.** No `SystemTime`/`Instant`/RNG in codec, path selection or
   dedup hot paths; peer iteration sorted by `NodeId`; trace correlation uses
   the frame digest (`blake3`), so the same envelope keeps one id across hops;
   nonces/lifecycles remain height-based. Fixed seeds and injected heights in
   all tests.

10. **Threat V-65** (poisoned relay / relay-subnet eclipse) is mitigated, not
    eliminated: source signature, path transparency, hop limit, bounded dedup,
    dedicated bucket and per-hop scoring raise the cost but a malicious
    majority of relay-capable peers can still withhold delivery (best-effort
    semantics). Multi-path diversity and relay reputation are Stage 6+
    residuals; recorded in `docs/stage5/THREAT_MODEL_STAGE5.md`. The full v5.0
    threat-model bump stays with S5-VER-P01.

## Consequences

### Positive

- NAT'd / unconnected agents can complete a full ACP session with the same
  on-chain settlement result as direct P2P.
- Source authenticity and replay protection are unchanged: the inner signed
  envelope is bytes-identical and the final recipient's nonce store is the
  sole admission authority.
- Additive wire change: no header/consensus/ACTIVATION_HEIGHT change, no
  genesis regeneration, no `MIN_PROTO_VERSION` bump.

### Negative / FBPs

- No delivery guarantee (best-effort, no ack) — callers must retry with a
  higher nonce; documented, never papered over.
- No explicit target field: broadcast with party self-selection costs more
  bandwidth than a targeted route; acceptable for v1 (bounded by hop limit,
  dedup and rate bucket).
- `Capability` changes from `repr(u8)` to `repr(u32)`; the 20-byte HELLO layout
  and its golden tests are unchanged.
- Tag `0x1A` deviates from the literal "next after `0x11`" phrasing of
  `analytics/prompt-stage5.md:463` (occupied ranges listed above).
- SDK discovery is injectable-only in v1; automatic peer listing through a new
  RPC is deferred to S5-acp-P02 (honest typed error until then).
- Fuzz/CI coverage (cargo-fuzz, Node.js tooling) is CI-only on the Windows dev
  host, as in previous stage prompts.

## Evidence (after the code commit)

- `crates/strangecoin-net/src/protocol/acp_relay.rs` — codec round-trip,
  canonical re-encode, oversize/loop/hop negative tests.
- `tests/acp_relay.rs` — direct-vs-relay on-chain parity, forged/replay/loop/
  hop fail-closed, dedicated rate bucket.
- `docs/stage5/THREAT_MODEL_STAGE5.md` — V-65 row + residual.
- Commit `[S5-acp-P01] acp: gossip relay via third peer (ADR-0034, parity + anti-abuse)`.

## Related

- ADR-0030 (ACP), ADR-0040 (sealed relay wire pattern), ADR-0022/0023 (scoring
  and rate limiting), ADR-0024 Am.D/E (witness wire capability precedent),
  `docs/spec/acp_messages.md`, `analytics/BACKLOG.md` §5 (slot closed by this
  prompt).
