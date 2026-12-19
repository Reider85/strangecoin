# Strangecoin Indexer (derived-data index + GraphQL)

**Status:** Implemented (2026-12-03, `[S4-core-P07]` — deviations in §8)
**Implementation prompt:** `analytics/prompt-stage4.md` §S4-core-P07
**Authoritative sources:** `analytics/ROADMAP.md` (Этап 4),
`analytics/ARCHITECT.md` §19.1.1 (off-chain agent registration),
`docs/ADR/0024-storage-schema-and-engine.md` (Amendment B — separate DB),
`docs/ADR/0028-strangecoin-as-cryptocurrency-for-ai-agents.md`
**Related specs:** [rpc_api.md](rpc_api.md), [explorer_api.md](explorer_api.md),
[acp_messages.md](acp_messages.md), [agent_integration.md](agent_integration.md)
**Spec index:** [README.md](README.md)
**Invariants enforced:** #23 (pure function of chain state), #26 (agent key
isolation — the indexer stores ids, never keys)
**Threat vectors:** V-21 (non-determinism), V-44 (subscription flood), V-45
(escrow-link forgery — the indexer only records handler-verified ACP messages)
**Spec version:** 1.1 (BF-S4-P03 — declarative subgraphs wired end-to-end)

## 1. Overview

The indexer turns node lifecycle events into normalized, queryable rows:
`blocks`, `txs`, `contract_events`, `agent_activity`. It closes the AI-P04
honesty debt: `agent_getActivity` no longer returns a hardcoded fixture but
reads the index through `strangecoin_api::ActivityIndex`, failing closed with a
typed error when no indexer is wired. It is *derived data*: deleting the
indexer DB only costs a rebuild from the chain — consensus is unaffected.

## 2. Architecture and storage

- Crate `crates/strangecoin-indexer/` (workspace member, optional root feature
  `indexer`). It depends on pure core, `strangecoin-storage` and the API-layer
  record types — **never** on the monolith or `strangecoin-net`.
- A **separate RocksDB** at `[indexer] path` (default `./data/indexer`), opened
  via the pinned `RocksDbEngine`. The node database schema stays
  `SCHEMA_VERSION=2`; no CF is added to `Cf::ALL` (ADR-0024 Amendment B).
- Rows live in the existing seven CFs behind indexer-local tags
  (`IndexPrefix::Block/TxByHeight/TxById/Event/ActivityByHeight/
  ActivityByAgent/SubgraphEntity/SubgraphEntityByHeight`); the `(height, hash)`
  cursor lives in `meta`. Every key is fixed-width big-endian → lexicographic
  order == numeric height order. Subgraph rows have two keys in the same atomic
  batch: an entity-first primary row and a height-first sweep row whose value
  is the primary key (BF-S4-P03). `INDEXER_FORMAT_VERSION=4`.
- `IndexerChainView` is the read seam over `BlockchainFacade`
  (`indexer_bridge::FacadeChainView`). `IndexerEvent` is the write seam:
  the node bridges `NodeEvent` → `IndexerEvent` through a bounded channel.

## 3. Ingestion, bootstrap, reorg

`IndexerService::run` consumes the event channel until shutdown; there is **no
wall-clock trigger**. On first start `bootstrap()` replays the canonical chain
height by height (one atomic batch per height, resumable via cursor) — EventBus
has no replay, so this path is mandatory.

- `BlockApplied{height,hash}` → verify the block via the view, delete any rows
  already stored at that height (idempotency), put block/tx/txid/event rows,
  update cursor — all in one `write_batch` + flush.
- `BlockReorged{old_tip,new_tip}` → walk down from the old tip comparing
  indexed hashes to canonical ones to find the common ancestor; **Phase A**
  deletes superseded rows (including both secondary indexes); **Phase B** puts
  the new tail; one atomic batch (S3-P09 pattern).
- Live event delivery to GraphQL uses a bounded `broadcast` (256); lagged
  subscribers are skipped. Consensus/ingestion never waits on a consumer.

## 4. Agent activity recognition

| Kind | Source | Fields |
|------|--------|--------|
| `acp_negotiate` / `acp_task` / `acp_settle` / `acp_revoke` | `AcpActivitySink` in `strangecoin-net` → `NodeEvent::AcpActivity` → indexer | authenticated `sender`/`counterparty` agent ids, message nonce, escrow txid (TASK/SETTLE/REVOKE), acceptance height, decoded canonical-JSON `message` + `sender_agent_id` + `signature` of the handler-verified envelope (all four kinds) |
| `batch` | `Transaction::Call` whose `to == [indexer] batch_executor` and whose calldata decodes with `strangecoin_core::batch::decode_execute` | outer txid, entry count, total value |
| `faucet` | outgoing transfer whose `from ∈ [indexer] faucet_addresses` | destination address, amount, txid |
| sponsor tx | successful S5-core-P06 / ADR-0032 `agent_sponsorTx` (live paymaster) | emitted as `sponsor_tx` from the node's sponsor-success event: agent id, `user_op_hash`, `sponsorship_id`, acceptance height, deterministic id; **not fabricated** on `-32020/-32021/-32022` or `-32601` rejects (no row and no fake "sponsored" marker) |

Activity ids are `blake3(kind|agent|counterparty|height|seq)` — stable and
deterministic. Rows are ordered `(height desc, id asc)` and page-capped.

### 4.1 Escrow lifecycle projection (`[S4-ui-P02]`, ADR-0024 Amendment C)

`NodeEvent::AcpLifecycle` is emitted by a read-only decorator over
`MetaLifecycleStore` after every successful `put()` — including the
height-based `sweep_timeouts_at` transition to `Timeout`. The indexer stores one
record per task under `IndexPrefix::EscrowLifecycle` plus a reverse
`EscrowByTxid` index; fields mirror `LifecycleRecord`:
`taskHash`, `agentA`, `agentB`, `state` (`Negotiated`/`Tasked`/`Settled`/
`Revoked`/`Timeout`), `escrowTxid`, `idBytes`, `deadlineBlock`,
`createdHeight`, `updatedHeight`. Lifecycle rows follow the node store's
semantics: keyed by task, **not reverted on reorg**. The indexer format is
fail-closed (v4 today; v2 at S4-ui-P02); an older indexer DB is rejected with
a regenerate hint.

## 5. GraphQL API

Opt-in listener on `127.0.0.1:<http_port>` (default 8550), `async-graphql
=7.0.17` + `async-graphql-axum =7.0.17`:

- `POST /graphql` — `blocks(fromHeight,toHeight,limit)`,
  `txs(...)`, `events(...)`,
  `subgraphEntities(entity,fromHeight,toHeight,first)` (BF-S4-P03),
  `agentActivity(agentId,counterparty,kind,fromHeight,
  toHeight,limit)` and
  `escrowLifecycle(agentA,agentB,escrowTxid,state,fromHeight,toHeight,limit)`.
- `GET /graphql/ws` — subscriptions `newHeads`, `agentActivity` (now a full
  `ActivityGql` row, including batch/faucet rows) and `escrowLifecycleUpdates`
  over the indexer's broadcast feed (graphql-transport-ws protocol).
- All lists are height-sorted and capped by `[indexer] max_page`. No wall-clock
  fields appear in any type; `limit` is clamped server-side (1..=max_page).

Example:

```graphql
{ agentActivity(agentId: "02ab…", limit: 10) { id kind height counterparty escrowTxid } }
```

## 6. Custom subgraphs (declarative only, wired in BF-S4-P03)

`[indexer] subgraph_mappings` lists explicit `.toml` files **or directories**
(all `*.toml` inside, paths sorted). At startup each file is parsed and
validated (non-empty contract/entity, `event` = 64 lowercase hex chars, unique
`(contract,event)` across files, whitelisted transforms and bounded
topic/data ranges); any error is fail-closed — the indexer/GraphQL listener is
not started with a partially installed mapping.

A rule maps `contract + event(topic0)` → entity with a fixed set of field
transforms (`topic{index}`, `data{offset,len}`, `literal{value}`). There is no
interpreter for arbitrary code and no WASM execution. During
`collect_block_ops` each receipt log (while the block is the tip — see FBP 3)
runs through the mappings in load order; the first matching rule produces one
`SubgraphEntityRecord` per log. Rows are stored under the `SubgraphEntity`
namespace plus the height-first `SubgraphEntityByHeight` sweep key, and are
exposed through `subgraphEntities(...)`. A reorg deletes both halves through
`delete_height_ops` in the same Phase A/B batch as other derived rows;
reindexing the same height is idempotent.

## 7. Configuration `[indexer]`

```toml
[indexer]
enabled = false          # opt-in; default off
http_port = 8550         # loopback only, distinct from rpc/explorer ports
path = "./data/indexer"  # MUST differ from [storage] path
max_page = 100
batch_executor = ""      # set to the deployed BatchExecutor address
faucet_addresses = []    # hot-wallet addresses for `faucet` rows
subgraph_mappings = []   # .toml files or directories of .toml mappings
```

Config validation fails at load on port collisions, `max_page ∉ 1..=1000`, or
`indexer.path == storage.path`.

## 8. Fixed deviations (FBP)

1. **Separate database, not new CFs in the node DB** — avoids a
   `SCHEMA_VERSION` bump / synchronized node upgrade for derived data
   (ADR-0024 Amendment B). Index tags live in the indexer crate.
2. **ACP export via a new net observer trait** (`AcpActivitySink`) plus a
   `NodeEvent::AcpActivity` variant, rather than letting `strangecoin-net`
   depend on the monolith EventBus (strangler boundary preserved).
3. **Receipts/contract events are tip-only** — the node has no receipts CF
   (ADR-0024); historical logs require a bootstrap/reindex while the block is
   the tip. Rows are honest about it, never silently empty-but-claimed-complete.
4. **Faucet funds have no on-chain marker** — recognized as ordinary transfers
   from configured hot-wallet addresses; the faucet service emits no event.
5. **`agent_getActivity` is wired into the opt-in `agent_*` listener** (AI-P06):
   the node keeps a clone of `IndexerStore`, passes `IndexerActivityClient` as
   `ActivityIndex` to `AgentApiServer`, and returns a typed `IndexerUnavailable`
   error (`-32017`) when `[indexer]` is off. No fixture rows are substituted.
6. **Escrow activity is now backed by real on-chain settlement** (AI-P08):
   ACP SETTLE/REVOKE/timeout rows record the escrow txid verified by the
   handler; with `[acp] escrow_contract` configured the production adapter
   submits the real `release`/`refund` call and requires a `Success`
   receipt. When no vault is configured the handler rejects escrow messages
   locally (`NotConfigured`) and the indexer emits no fabricated activity.
7. **Index values use JSON (serde struct field order)** — derived/API-layer
   data, not consensus wire formats; byte-identical for identical rows.
8. **Bootstrap from genesis is O(chain length)** on first run — no snapshot
   format for the indexer in this stage; the persisted cursor makes later
   restarts incremental.
9. **ACP payload is the handler-verified envelope, not raw wire bytes** (ADR-0024
   Amendment C): `details.message` is the canonical JSON of the decoded
   `AcpMessage`; the 64 KiB wire cap still applies. Rejected frames never reach
   the sink, so the console never displays unauthenticated activity.
10. **Escrow lifecycle is not reorg-aware** — `MetaLifecycleStore` has no revert
    path and the projection mirrors it; reorgs do not roll terminal states back.
    This is labelled in the console, never presented as canonical-chain truth.
11. **`INDEXER_FORMAT_VERSION` is fail-closed** — older indexer databases are
    derived transport artifacts and must be regenerated, not auto-upgraded
    (v4 adds the subgraph sweep index; no rows existed under the old
    `SubgraphEntity` tag).
12. **No glob dependency** — `subgraph_mappings` accepts explicit files and
    directories (sorted `*.toml`), not shell glob patterns like `path/*.toml`
    (no new pinned crate for a config convenience).
13. **Mappings are validated structurally, not against chain contents** —
    an unknown contract/event is a non-matching log, i.e. produces no entity
    row; the loader cannot know which addresses will emit logs before ingest.
    Whitelisted transforms only; malformed declarations are typed rejects.
14. **Subgraph rows inherit tip-only log coverage** — like `events`, mapping
    results exist for logs observed while the block was the tip; historical
    logs require a bootstrap/reindex at that height. No entity is fabricated
    for logs the node never exposed.
15. **Verification scope (BF-S4-P03)**: `cargo check --workspace`,
    `clippy --all-targets -- -D warnings`, `cargo fmt --all -- --check`,
    `cargo test -p strangecoin-indexer` (13) and
    `cargo test --features indexer --test indexer` (5) are green locally;
    a full `cargo test --workspace` was interrupted by the host's disk/link
    budget (23 GB free, `target/` >560 GB), so the remaining suites are
    CI-authoritative. Affected `agent_rpc`/`agent_console_e2e` targets were
    compile-checked (`--no-run`) locally.

## 9. Verification evidence

- `crates/strangecoin-indexer/src/schema.rs` — key ordering, cursor round-trip,
  agent-index grouping (determinism).
- `crates/strangecoin-indexer/src/subgraph.rs` — declarative mapping golden +
  out-of-range/invalid/declaration-duplicate rejection, deterministic loader.
- `crates/strangecoin-indexer/src/schema.rs` — primary/sweep key ordering.
- `crates/strangecoin-indexer/src/graphql.rs` — deterministic snapshot of a
  `blocks` query (and `subgraphEntities`, BF-S4-P03) with in-process execution.
- `tests/indexer.rs` (feature `indexer`) — EventBus-driven indexing with
  idempotent reindex; reorg rollback/reindex with a switched chain view;
  two-agent ACP negotiation through the real `AcpHandler` → index →
  `agent_getActivity`; one-signature batch recognition from `encode_execute`.
- `tests/agent_console_e2e.rs` (`[S4-ui-P02]`) — full node with `[indexer]` +
  agent relay, two agents negotiate→task→settle plus a height-driven timeout
  sweep; asserts real `agentActivity`/`escrowLifecycle` rows over GraphQL and
  exports the recorded responses as the console's golden fixture.
- CI: `cargo test -p strangecoin-indexer`, `cargo test -p strangecoin-api`,
  `cargo test -p strangecoin-net --features acp`, root
  `cargo test --features indexer --test indexer -j 2`; clippy `-D warnings`.
