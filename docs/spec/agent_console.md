# Strangecoin Agent Console (web)

**Status:** Implemented (2026-12-07, `[S4-ui-P02]`) — tests/evidence in §5.
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-ui-P02 (590–611).
**Authoritative sources:** `docs/ADR/0031-professional-ui-replacement.md`
(Amendment F), `docs/ADR/0036-web-ui-stack.md` (Amendment A), `docs/ADR/0024-
storage-schema-and-engine.md` (Amendment C).
**Related specs:** [indexer.md](indexer.md), [acp_messages.md](acp_messages.md),
[agent_integration.md](agent_integration.md), [mcp_server.md](mcp_server.md),
[ui_web.md](ui_web.md).
**Spec version:** 1.0

## 1. Scope and honesty rule

Five read-mostly surfaces over **real** data: activity feed, ACP inspector,
escrow monitor, `agent_*` playground and MCP catalogue. No production code path
may construct sample rows. A fixture backend exists only in `tests/` and is
injected explicitly (precedent: `tools/explorer/web/tests/fixtures.ts`). If a
surface is unconfigured (`graphqlUrl`/`agentRpcUrl`/`mcpHttpUrl` = `null`) or a
backend answers with a typed error, the UI renders `Unavailable` plus the
backend code — never an empty-but-successful-looking timeline.

## 2. Runtime configuration

`public/agent-console-config.json`, loaded with `cache: 'no-store'` by the
shared `tools/web-kit/ts/config.ts` loader (build-time `VITE_*` fallbacks):

```json
{
  "graphqlUrl": null,
  "agentRpcUrl": null,
  "explorerApiBaseUrl": null,
  "mcpHttpUrl": null
}
```

All listeners are loopback-only; cross-origin browser access requires an
operator reverse proxy putting them under one origin (same constraint as the
explorer, `docs/spec/ui_web.md` §3). `null` means "not configured" and yields a
typed unavailable marker.

## 3. Surfaces and data contracts

### 3.1 Activity feed (`#/activity`)

- Seed: GraphQL `agentActivity(agentId, counterparty, kind, fromHeight,
  toHeight, limit)` → `ActivityGql { id, height, seq, kind, agentId,
  counterparty, txid, escrowTxid, details }`; ordered `(height desc, id asc)`.
- Live: GraphQL `agentActivity` subscription now yields the full row; batch and
  faucet rows are published on the same bounded broadcast feed. On each frame,
  refetch the query window and merge by `id` (dedup, deterministic sort).
- Filters: `agent_id`, `counterparty`, `kind` (`acp_negotiate`/`acp_task`/
  `acp_settle`/`acp_revoke`/`batch`/`faucet`), height range. `agentId` and
  `counterparty` are symmetric filters in the indexer (`docs/spec/indexer.md`
  §4); the UI labels them accordingly rather than pretending directionality.
- Sponsor activity is produced live by a successful S5-core-P06 / ADR-0032
  `agent_sponsorTx` (kind `sponsor_tx`, sorted with the other indexed rows).
  Rejects (`-32020/-32021/-32022`) and nodes without the live surface produce
  **no** row — never a fabricated "sponsored" marker.

### 3.2 ACP inspector (`#/acp/:id`)

- `details.message` is the canonical JSON of the handler-verified `AcpMessage`
  (ADR-0024 Amendment C), so all four wire kinds are decodeable client-side:
  `ACP_NEGOTIATE` (quote optional, B→A), `ACP_TASK` (escrow txid + deadline),
  `ACP_SETTLE` (both signatures), `ACP_REVOKE` (`revoke_signature_b` omitted for
  timeout). Envelope adds `sender_agent_id` and `signature`.
- Timeline = activity rows grouped by escrow txid (TASK), or by ordered
  `(agentId, counterparty)` for the negotiate quote round-trip; terminal rows
  `acp_settle`/`acp_revoke` close the timeline. Escrow txid links to
  `#/escrow?txid=…` and to the explorer tx page (`explorerApiBaseUrl`).
- Agent ids are bare lowercase hex compressed secp256k1 pubkeys (no `0x`);
  signatures are 128 hex chars. The inspector never accepts an unverified
  pasted frame as "accepted" — it labels local decodes as `local-decode`.

### 3.3 Escrow monitor (`#/escrow`)

- GraphQL `escrowLifecycle(agentA, agentB, escrowTxid, state, fromHeight,
  toHeight, limit)` → `EscrowLifecycleGql` with the five AI-P08 states
  `Negotiated`/`Tasked`/`Settled`/`Revoked`/`Timeout`, `taskHash`, `escrowTxid`,
  `idBytes`, `deadlineBlock`, `createdHeight`, `updatedHeight`.
- `escrowLifecycleUpdates` subscription reflects the height-driven timeout
  sweep immediately; `Timeout` needs no wall clock and no `acp_revoke` row.
- Summary volumes are derived from the displayed records (deterministic,
  sorted by `taskHash`): `totalVolume` sums negotiated `quote.amount_sc` from
  activity rows keyed by `(agentA, agentB, nonce)`, `byState` counts lifecycle
  states; zero tasks → `0`, tasks without quotes → typed `Unavailable`, partial
  coverage marked `data-partial="true"` (BF-S4-P06). Lifecycle records are not
  reorg-reverted (node semantics)
  — a visible notice states that; the UI does not claim canonical-chain truth.

### 3.4 `agent_*` playground (`#/playground`)

- Read methods (`agent_getSessionInfo`, `agent_getBalance`, `agent_getNonce`,
  `agent_getActivity`, `agent_getBatchStatus`, `agent_getBatchReceipts`,
  `agent_estimateTaskCost`) accept an in-memory session.
- Session acquisition uses the two-step `agent_getSession` challenge; the
  browser signs the 32-byte challenge with RFC 6979 via pinned
  `@noble/curves`, checks that the recovered pubkey equals the entered one, and
  holds `SessionToken` in memory only (never localStorage/config/logs).
- Write methods (`agent_signAndSubmitBatch`, `agent_acpSend` and, since
  S5-core-P06, `agent_sponsorTx`, `agent_sponsorTransaction`,
  `agent_getSponsorships`, `agent_revokeSponsorship`) require the user to
  explicitly re-enter a bearer session token and confirm a warning; the UI
  never auto-submits. Sponsor methods go through the real client: a genuine
  `-32601` surfaces as typed `NotAvailable`, `-32020/-32021/-32022` as typed
   paymaster errors. The `playground.notImplemented` catalogue key is retained
   for genuinely unimplemented methods only. **S5-ui-P02 closeout (ADR-0036
   Amendment G):** Activity shows sponsor context (`sponsor_paymaster` /
   sponsor verdict from `ACP_NEGOTIATE.fee_quote`) and a UserOp-state filter;
   the Playground additionally exposes the catalog-driven `submit_userop`
   MCP tool (read-only by default, write only with an explicitly entered
   session bearer, same fail-closed rule as `WRITE_METHODS`). All UserOp and
   sponsor labels come from live data; absent lifecycle/sponsor data renders an
   explicit unavailable state, never a stub badge.
- Honesty markers passed through verbatim: `receipts_available=false`,
  `pending_available=false`, `fee_market_active` (false before SCIP-3,
  otherwise a real base fee + tip quote from `agent_estimateTaskCost`;
  S5-core-P03 removed the fixed-fee marker), `-32017` (indexer unavailable),
  `-32040` (signing unavailable), `-32048..-32051` (relay).

### 3.5 MCP catalogue (`#/mcp`)

- Source of truth: generated `sdk/catalog/catalog.json` (7 tools, 4 resource
  templates) — not the prose spec, which is known to drift (`docs/spec/
  mcp_server.md` §11.2). A parity test compares the imported copy with the
  generated file.
- Each entry renders name/description/inputSchema plus a connection snippet:
  stdio `strangecoin --mcp-stdio --mcp-data-dir …`, HTTP+SSE with Noise-XX
  handshake, and the `mcp-cli` config recipe from `docs/agents/cookbook.md`.
  The SSE origin is read from `mcpHttpUrl` in the runtime sidecar; when
  unconfigured the snippet renders a typed `Unavailable` marker, never a
  hardcoded loopback literal (BF-S4-P06). `submit_tx` is marked as a write
  tool requiring `session_token` on every transport.

## 4. Shared kit, determinism, a11y, i18n

- `tools/web-kit/ts/` owns the config loader, i18n loader and presentational
  primitives; both SPAs import them and use `tools/web-kit/tokens.css`. No
  second token source: since S4-ui-P04 `tools/web-kit/gen_tokens.py --check`
  verifies both the CSS and the egui data generated from the same TOML; the
  console's previously undefined semantic vars (`--sc-font-mono`,
  `--sc-info-*`, `--sc-*-bg`, `--sc-surface-alt`) are now generated roles.
- Render output is a pure function of backend responses + locale + theme: no
  `Date.now()`, `Math.random()`, wall-clock fields or unsorted maps in render
  paths. Feed is sorted `(height desc, id asc)`; peers/accounts sort by id.
- Same WCAG AA gates as S4-ui-P01: 2 px focus ring, 44 px targets, skip link,
  labelled controls, semantic tables, `axe-core =4.9.1` with 0 critical in
  jsdom (`color-contrast` disabled there; the Python contrast check is the
  real contrast gate), light/dark themes.
- i18n: flat dot-namespaced keys, 100 % key parity across en/ru/zh, no empty
  values, deterministic `{name}` interpolation. Catalogs are generated from
  `assets/design/i18n/{en,ru,zh}/console.ftl` + `key_map.toml` by
  `tools/web-kit/gen_i18n.py --check` (S4-ui-P04); web focus/DOM assertions were
  added to `tests/a11y.test.tsx`.

## 5. Tests and evidence

- Rust e2e: `tests/agent_console_e2e.rs` (features `indexer`, `rpc`, `net`,
  `vm-wasm`) — in-process wiring of the **same** components a full node uses
  (facade, `RealEscrowVault`, `AcpHandler`, `NotifyingLifecycleStore`,
  `EventBus` → `IndexerService`, GraphQL schema). Two agents complete
  negotiate/quote, deposit, task, settle, mutual revoke and a height-driven
  timeout sweep; all four ACP wire kinds and `Settled`/`Revoked`/`Timeout`
  projections are asserted over GraphQL. Recorded responses become the
  committed TS golden fixture (browser vectors cross-check RFC 6979/blake3).
- TS: API-client decoding, golden shapes/honesty, i18n parity, page smoke with
  snapshots, axe a11y, catalogue parity. Fixtures are **recorded real
  responses**, not invented mocks; the fixture backend is test-only.
- CI: job `agent-console-web` mirrors `web-ui` (Node 22.23.5, `npm ci`, build,
  test, axe, `npm audit --audit-level=high`, artifact) and re-runs
  `gen_tokens.py --check`. On hosts without Node these npm results are CI-only
  and must be labelled as such.

## 6. Fixed deviations (FBP)

1. Indexer payloads are decoded envelope JSON, not raw wire frames: the wire
   decoder lives in `strangecoin-net` and rejected frames must never be shown
   as activity (handler-verified only).
2. Escrow lifecycle is projected from node events into the indexer DB and is
   not reorg-reverted; the console labels it explicitly (ADR-0024 Amendment C).
3. `INDEXER_FORMAT_VERSION=2` rejects v1 indexer DBs with a regenerate hint —
   derived data, no auto-upgrade.
4. The playground signs challenges in-browser with a pinned npm crypto
   dependency; the bearer token stays in memory, and a manual paste option is
   retained for read-only inspection.
5. The e2e uses in-process node wiring rather than a spawned full-node process:
   `sc devnet start` does not wire the indexer/agent listener, and a generated
   config with a pre-deployed vault address would need a second bootstrap
   process. All production seams are the same types; only process topology
   differs.
6. Node is not on the dev host PATH; build/test/axe/audit were executed locally
   with the portable Node 22.23.5 used by S4-ui-P01, but `npm ci` and artifact
   upload remain CI-authoritative (`agent-console-web` job). Contrasts are
   checked by `gen_tokens.py --check` because jsdom has no layout engine.
7. `S5-ui-P03` (ADR-0033 PWA-first): `tests/responsive.test.ts` asserts the
   mobile-breakpoint/viewport/manifest contract in jsdom, not real layout or
   touch gestures (manual PR review); no service worker, SVG-only icon, no
   native wrapper in Stage 5.
