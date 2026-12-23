# ADR-0024: Storage Schema and StorageEngine Trait

## Status

Accepted (2026-10-30) — S3-P01

**Amendment A (2026-11-28, BF-S3-P02) — Value encoding & schema v2.** The
original §Decision "Values" row promised canonical bytes for `AccountState`,
but S3-P07 implemented a fixed-order `serde_json` value (documented deviation:
core had no binary account codec). That deviation is now closed:

- **Canonical account value codec** lives in pure `strangecoin-core`:
  `encode_account`/`decode_account` with
  `[version=2][tag][balance u64 BE][nonce u64 BE]` + contract
  `[code_hash 32][storage_root 32]` (18 / 82 bytes). It is a *value* format,
  independent of the block/tx wire `FORMAT_VERSION`; block hashes are
  unaffected. Golden vectors, proptest round-trips and strict decode
  negatives pin it in `crates/strangecoin-core/tests/account_codec.rs`.
- **`SCHEMA_VERSION` 1 → 2.** `meta.schema_version` is now 2 for newly
  created databases. Version **1 is a known readable legacy version** (same
  key layout, flat-JSON account values) and is accepted by the open guard
  only for the rewrite window; any other version remains fail-closed with
  `StorageError::SchemaVersion`, and a non-4-byte value stays `Corrupt`.
- **Compatibility strategy: read-both / write-new + one-shot rewrite.**
  `src/storage/codec.rs` decodes v1 JSON (`{` first byte) or v2 binary and
  only ever writes binary. On open, `src/storage/upgrade.rs` rewrites all
  `state` and `state_history` account values (skipping S3-P12 expiry
  markers) and flips `meta.schema_version` to 2 in the **same atomic
  WriteBatch** + flush. A crash before the batch leaves v1 intact and the
  rewrite is retried; no silent engine-level auto-upgrade was introduced.
  `contract_storage` slot values stay raw opaque bytes (already binary,
  key-framed) — no framing change.
- **Snapshot format version 2** (ADR-0026 amendment): account bodies use the
  same core codec, are re-canonicalized on export, and v1 `.scsnap` files
  are rejected with an actionable "regenerate snapshot" error (transport
  artifacts get no back-compat).

**Amendment B (2026-12-03, S4-core-P07) — Indexer storage: separate database.**
The Stage 4 indexer keeps normalized blocks/txs/contract-events/agent-activity
in its **own RocksDB** at `[indexer] path` (default `./data/indexer`), opened
through the same pinned `RocksDbEngine` as the node database. It reuses the
seven ADR-0024 column families but namespaces its records with indexer-local
key tags (`IndexPrefix` in `crates/strangecoin-indexer/src/schema.rs`);
**`SCHEMA_VERSION` of the node database stays 2** and `Cf::ALL` is unchanged —
adding CFs to shared `strangecoin-storage` would force a version bump and a
synchronized upgrade of every node for data that is derived, not consensus.
The indexer persists its own `(height, hash)` cursor in its `meta` CF and
rebuilds from the chain on first run (EventBus has no replay). Reorg rollback
uses the S3-P09 Phase A (delete superseded index keys) → Phase B (put new
tail) ordering inside one atomic batch; idempotent reindex is required by
construction. All index keys use fixed-width BE integers so lexicographic
order equals height order (V-21). GraphQL/TOML subgraph mapping are API-layer
concerns, not part of the storage schema.

**Amendment C (2026-12-07, `[S4-ui-P02]`) — indexer ACP payload and escrow
lifecycle projection.** The indexer's *own* database gains two additional
namespaces (still no CF change, node `SCHEMA_VERSION` stays 2):
`IndexPrefix::EscrowLifecycle` and `EscrowByTxid` hold the authoritative
AI-P08 lifecycle record projected from `NodeEvent::AcpLifecycle` on every
`AcpLifecycleStore::put` — including `sweep_timeouts_at`'s `Timeout` transition
(higher-than-deadline block height, never wall clock). Accepted ACP messages
currently export only `kind/sender/counterparty/nonce/escrow_txid`; the
`AcpActivity` seam now also carries the **decoded canonical-JSON message** from
the handler-verified envelope (all four `ACP_*` kinds; 64 KiB wire cap still
applies), stored inside the existing opaque `details` JSON of the activity row.
Neither surface stores private keys, wall-clock fields or unverified payloads
(the handler rejects before the sink fires). `INDEXER_FORMAT_VERSION` moves 1 →
2 because old rows lack the new projections; an existing indexer DB is rejected
with an actionable "regenerate index" message — it is derived data, never
consensus. Lifecycle records follow the node's `MetaLifecycleStore` semantics:
they are keyed by task and **not reverted on reorg** (the node store has no
revert path); the console labels that as a known limitation instead of
fabricating history. Node and indexer databases remain physically separate
(Amendment B unchanged).

**Amendment D (2026-12-08, `[S4-res-P02]`) — P2P witness wire semantics (v1 format).**
Stage 3 left the canonical state-witness codec and `verify_incoming_block_with_witness`
as node-API only; the residual risk was that a block arriving on the wire with a
missing/forged witness was never exercised because witnesses did not travel on
the wire at all. This amendment fixes the wire semantics: the decisions below
were settled before implementation, but the amendment text landed in the same
atomic commit as the wire code (`fa44be7`) — BF-S4-P09 process correction, see
`analytics/retro-stage4.md`:

- **Two new tagged messages** behind the `witness` net feature (enabled by the
  root `net` feature): `GET_WITNESS = 0x15` (`network_id` BE + 32-byte block hash)
  and `WITNESS = 0x16` (same envelope + BE length + canonical witness bytes).
  Tags are appended after S4-res-P01's `0x12..=0x14`; unknown tags keep the
  S2-P18 log-and-ignore forward-compatibility rule. HELLO advertises
  `Capability::Witness = 0x20` **only when `[sync] enabled`**, matching the
  snapshot capability gate; a peer without the bit is never sent a witness.
- **Canonical codec v1 is reused verbatim** (`WITNESS_FORMAT_VERSION = 1`,
  `serialize_state_witness`/`deserialize_state_witness` from
  `strangecoin-core`): no new witness body format, no version bump here. The
  wire envelope only caps the body size and validates framing before
  allocation. `WITNESS_FORMAT_VERSION = 2` with storage-sibling proofs belongs
  to S4-res-P03 and is negotiated through capability/version, never by
  silently reinterpreting v1 bytes.
- **Witness is optional to the block and addressed by block hash**, in the
  full-node-serves-light-peer model: a requester that already has a verified
  parent root may ask any witness-capable peer for the witness of a known
  block hash. The response is not a consensus input — it is an attestation
  whose acceptance requires `verify_block_stateless(parent_root, block,
  chain_id, witness)` to succeed against that already-verified parent.
- **Fail-closed reception:** malformed envelope, wrong network id / block
  hash, decoder rejection, or stateless verification failure all reject the
  witness, never fall back to trusting it; the requesting peer records a
  `WitnessViolation` (units feed the S2-P17 scoring ladder). Absence of a
  witness-capable peer or capability mismatch is an honest typed error, not a
  fabricated verification success.
- **Deep-history witness cache is an implementation detail**: an in-memory
  LRU on the full node keyed by `block_hash` (content-addressed, therefore
  reorg-safe), capacity `[sync] witness_cache_capacity` (`0` = off), reusing
  the `CachedEngine` LRU pattern (`lru = "=0.19.0"`, deterministic eviction,
  no clock/RNG). A cached witness is byte-identical to the freshly built one
  (BF-S3-P04 equivalence), so eviction order cannot change a verification
  result. No storage schema or `SCHEMA_VERSION` change.
- **Fuzzing:** `fuzz_targets/state_witness_decode.rs` drives the pure core
  decoder with a round-trip property; coverage-guided runs live in the
  nightly matrix (CI-only), with the documented stub-harness fallback on the
  Windows host.

**Amendment E (2026-12-08, `[S4-res-P03]`) — Witness v2: stateless VM verification
of contract blocks (BF-S3-P03 variant A).** Stage 3 deliberately shipped
variant B: `verify_block_stateless` rejects any block containing
`Transaction::Create`/`Transaction::Call` with
`CoreError::ContractBlockUnsupported` before looking at the witness. This
amendment closes that residual: a light client can execute the contract VM
against a *reconstructed partial state* and still anchor every input to the
already-verified parent state root. The wire bump is allowed pre-mainnet and
is recorded as breaking in `Changelog.md` 4.0.0; after mainnet freeze any
further witness-format change requires a SCIP with activation height.

- **Two codecs, one envelope family.** `WITNESS_FORMAT_VERSION` becomes `2`
  for the new canonical codec; the v1 codec and its decoder remain byte-stable
  and are accepted **read-only** by `deserialize_state_witness_v2`. A v1 body
  decoded through the v2 API carries no code preimages/storage proofs, so a
  contract block verified from it fails closed with a typed error — v1 bytes
  are never silently reinterpreted as v2 (Amendment D §"Canonical codec v1").
- **Storage-sibling proofs.** `AccountProof` gains an ordered set of
  `(slot_key, value, 256 SMT siblings)` entries for **every** storage slot of
  each touched contract. Each proof is folded against the contract's
  pre-state `storage_root` with the existing domain-tagged storage sub-trie
  (`0x03`, depth 256); the empty-storage sentinel `[0u8; 32]` commits to an
  empty slot set. Completeness is enforced by recomputing
  `contract_storage_root` over the reconstructed slot map and comparing it to
  the proven root — a missing slot cannot pass. Proving the *full* slot set
  (rather than a VM read-set) is an explicit simplicity/determinism trade-off:
  it is bounded by `MAX_STORAGE_PER_CONTRACT` and the wire cap, and avoids
  changing the `VmExecutor` trait or the host storage functions.
- **Code preimages.** A `Call` to an already-deployed contract needs the WASM
  bytes, not just `code_hash`: v2 proofs carry `code` for contract accounts
  and the verifier checks `blake3(code) == code_hash` before
  `VmExecutor::register_code`. Precompile-only calls need no code. Code bytes
  are capped by `MAX_CODE_SIZE` before allocation.
- **VM in the verify path, core stays 0 I/O.** A new core function
  `verify_block_stateless_with_vm<V: VmExecutor>(parent_root, block, chain_id,
  witness, &mut V)` verifies proofs, rebuilds `State { balances,
  contract_storage }`, registers the proven code, applies the block with
  `apply_block_with_vm`, recomputes each touched contract's post
  `storage_root`, and folds the post accounts into
  `SparseMerkleTrie::root_after_updates` for comparison with the header. The
  old 4-argument `verify_block_stateless` stays transfer-only/v1, so v1 peers
  and all prior tests keep their exact semantics.
- **Graceful v1/v2 negotiation.** Two new tagged wire messages
  `GET_WITNESS_V2 = 0x17` / `WITNESS_V2 = 0x18` reuse the v1 envelope shape
  (no HELLO field, no `MIN_PROTO_VERSION` bump — that would drop v1 peers).
  HELLO adds `Capability::WitnessV2 = 0x40` under the same `[sync] enabled`
  gate; a client requests v2 only from an advertising peer, and a
  version/capability mismatch is an honest typed error with **no**
  `WitnessViolation` penalty. New tags are added to `KNOWN_TAGS`: an omitted
  tag would be silently ignored as `UnknownMessage` (S2-P18 rule).
- **Gas bounds.** The verify path applies the same pure aggregate check as a
  full node (sum of `Create`/`Call` `gas_limit` ≤ `BLOCK_GAS_LIMIT`) and never
  grants a frame a larger budget than the transaction declares. Exhaustion,
  proof failure, code-hash mismatch and version errors are typed `CoreError`
  variants — no panic, no unbounded loop, never an `Ok` fallback.
- **Fail-closed decode/filtering.** v2 decoding rejects unknown versions,
  non-canonical ordering (accounts by address bytes, slots by key), mixed
  `code_hash`/`storage_root` tags, wrong sibling counts, code/slot counts that
  cannot fit the remaining bytes before allocation, and trailing bytes. Both
  the account-trie and storage-trie proofs are mandatory.
- **Fuzzing.** `state_witness_decode` dispatches on `data[0]`: version 1 keeps
  the v1 round-trip property, version 2 exercises the new decoder; coverage
  runs stay in the nightly matrix (CI-only, stub harness on the Windows host).
- **Numbering FBP.** The prompt literal says "Amendment C", but slot C was
  taken by `[S4-ui-P02]` and D by `[S4-res-P02]` (`analytics/BACKLOG.md:53`);
  the next free sequential letter is **E**. This is a documentation deviation
  only — no protocol/consensus content was moved between amendments.

**Amendment F (2026-12-22, `[S5-ui-P01]`) — Derived fee projections on the
explorer REST surface.** No storage schema, CF layout, `SCHEMA_VERSION` (2),
or index key changes: the explorer's derived read model
(`docs/spec/explorer_api.yaml`) gains

- `GET /api/v1/fees` — fee-history window (`oldest_block`, `base_fee_per_gas`,
  `gas_used_ratio`, `reward`), deterministic low/standard/high presets,
  `burn_total`, `reward_split { burned, miner }`, `active`, `window_blocks`,
  and an explicit `source` (`"receipts"` for tip, `"reservations"` for window
  history), computed from `ChainBackend` + core `fee_market` pure functions;
- `BlockSummary` — `gas_used`, `gas_limit`, `gas_target`, `base_fee_per_gas`,
  `gas_source`;
- `TxDetail` — `fee_breakdown { max_fee_per_gas, max_priority_fee_per_gas,
  base_fee_per_gas, effective_gas_price, gas_used, burned_fee, miner_tip,
  available }`.

Historical receipts are not persisted (ADR-0024, ADR-0039 §5 FBP), so
`gasUsedRatio` and window burn/reward use `tx_gas_limit` reservations with an
explicit `source` marker; the tip block uses real `tip_receipts()` and
`decompose_fee`. Before SCIP-3 activation the fee surface returns `active:
false` with zeroed fee fields rather than estimates. All projections are pure
functions of committed chain state (invariant #23) and stay implementation
details (no consensus rule).

**Amendment G (2026-12-23, `[S5-ui-P02]`) — Derived UserOp / paymaster views
on the explorer REST surface.** No storage schema, CF layout, `SCHEMA_VERSION`
(2), or index key changes: the derived read model
(`docs/spec/explorer_api.yaml`) gains

- `GET /api/v1/userops?cursor=&limit=` — deterministic pooled UserOperations
  plus a bounded height-keyed lifecycle digest from `NodeEvent::UserOpLifecycle`
  via `ChainEvent::UserOpLifecycle`, with explicit `source` and
  `historical_available` flags;
- `GET /api/v1/userops/{hash}` — pool entry, lifecycle rows and tip-only
  receipt (no fabricated historical receipts);
- `GET /api/v1/paymaster/{address}?agent=` — on-chain deposit from the
  paymaster contract slot `blake3(agent)` and node-local `[paymaster]`
  policy/quota snapshot, with `policy_available` / `deposit_available` /
  `quota_available` flags so node-local config is never presented as chain
  state;
- `TxDetail.sponsor` — derived from `core::aa::decode_bundle` +
  `paymaster_address` on EntryPoint `0x08` calls, or `null` when no sponsor
  exists.

All projections are pure functions of committed chain state / explicit
node config (invariant #23) and stay implementation details (no consensus
rule).

## Context

ADR-0008 (Accepted) decided *that* Strangecoin migrates from `rusty-leveldb`
to RocksDB via a `StorageEngine` trait with a `migrations.rs` one-shot and a
`storage.engine` config flag — but it deliberately left the **concrete
schema** open ("the trait is defined in Stage 3"). Stage 3 is that stage.
Before any storage code lands, the on-disk layout, versioning semantics and
config surface must be fixed, or the migration will be re-done twice.

The *actual* LevelDB schema (verified in HEAD `db116f9`, `src/storage/mod.rs`
+ `src/blockchain/state_cache.rs`) is a thin `Arc<Mutex<rusty_leveldb::DB>>`
wrapper over five ad-hoc entries:

| Key (UTF-8 bytes) | Value | Problem |
|---|---|---|
| `b"chain"` | serde_json `Vec<Block>` — **the entire chain as one blob** | every `save_state()` rewrites the whole chain: O(chain length) write amplification per block |
| `b"balances"` | serde_json `HashMap<String, AccountState>` | full-state rewrite per save |
| `b"contract_storage"` | serde_json sorted `(addr, slots)` vector | full rewrite per save |
| `b"difficulty"` | serde_json `u32` | fine, but rides the same rewrite |
| `"{sender}:{nonce}"` | serde_json `Transaction` (mempool) | loaded by **full-DB scan**; never deleted — mined/stale txs accumulate forever |

Additional forces at play:

- **No schema version, no column families.** Legacy compatibility is
  handled by ad-hoc runtime hacks at open time
  (`migrate_initial_wallet_balance`, `migrate_addresses_to_bech32`,
  dual-format balance parsing). ROADMAP3 Этап 3 explicitly requires
  `schema.rs` (`KeyPrefix` enum, versioning) and
  `current_schema_version` in `m/schema_version`.
- **Dead config key.** `config.storage.path` (`./data/leveldb`) is
  validated but never used; the real path is `<exe_dir>/blockchain_db_{port}`
  (`db_path_for_port`). Operators cannot relocate the DB. The migration must
  close this bug, not carry it over.
- **ROADMAP3 CF list** specifies `chain`, `state`, `transactions`,
  `nonces`, `meta`, `peers`, `mempool_cache` — two of those names do not
  match the implemented architecture (see deviations below) and must be
  reconciled explicitly rather than silently.
- **Lock ordering.** Stage 1 nests `Arc<Mutex<DB>>` as the innermost lock
  level (AGENTS.md Lock Ordering). `rocksdb::DB` is thread-safe: the
  migration *removes* a lock level from the hierarchy — a documented
  improvement, not a side effect.
- **Invariant #1** (state cache rebuild from chain wins over any persisted
  cache) and the pure-core boundary (storage values that are consensus-
  derived stay derived) constrain what is allowed to become persistent.
- **Determinism (V-21 extension).** Key encoding must be pure functions;
  any height/time-like component in keys uses explicit big-endian `u64`
  parameters, never wall clock.

## Decision

**We will introduce `crates/strangecoin-storage` (S3-P04) exposing a
`StorageEngine` trait over seven RocksDB column families with a versioned
key schema (`SCHEMA_VERSION = 1`, superseded to **2** by Amendment A for
canonical binary account values), per-block/per-account/per-transaction
value keys (eliminating the chain blob), and a fail-closed schema-version
guard; upgrades happen only at the monolith edge (`migrations.rs` for the
legacy LevelDB blob, `upgrade.rs` for the v1 → v2 account rewrite), never
implicitly inside the engine.**

| Aspect | Decision |
|---|---|
| Engine | RocksDB via the `rocksdb` crate (per ADR-0008; redb/sled not revisited) |
| Column families | **7**: `meta`, `blocks`, `state`, `transactions`, `contract_storage`, `state_history`, `mempool` (table below) |
| Key encoding | pure functions in `schema.rs`: big-endian `u64` for heights/nonces, raw address/slot/txid bytes; lexicographic key order == numeric order for height-prefixed keys |
| Values | **opaque bytes** at the engine boundary; encode/decode of core types (`Block`, `AccountState`, `Transaction`) happens at the monolith edge. `strangecoin-storage` may depend on `strangecoin-core` (pure, 0 I/O) for the snapshot/witness modules (S3-P11/S3-P13); the reverse dependency is forbidden |
| Schema versioning | `meta.schema_version: u32`; legacy LevelDB blob layout = **0**, this schema = **1**, canonical-binary account layout = **2** (Amendment A); fresh DB → initialize to 2; existing DB with any other version than 1 or 2 → `StorageError::SchemaVersion { found, expected }` fail-closed; bad length → `Corrupt`; upgrades only at the monolith edge (S3-P08 / BF-S3-P02) |
| Trait surface | `get` / `put` / `delete` / `write_batch` (atomic) / `iterate_prefix` (sorted, deterministic) / `flush`; `Cf` enum mirrors the CF list; **raw DB handle never leaves the crate** (ADR-0008 Decision, now binding) |
| Concurrency | `rocksdb::DB` is thread-safe ⇒ no `Arc<Mutex<DB>>` inside the engine; the DB-lock level disappears from the monolith lock ordering (S3-P07 documents the new order) |
| Write path | adopt-block writes **O(changed records)**: changed accounts → `state`, block → `blocks` + `hash → height` index, txs → `transactions` (`txid → (height, tx_index)` index + raw copy) + `mempool` deletes, touched pre-state → `state_history`, touched contracts → `storage_root` cache; reorg deletes the superseded fork's index records before the new-tail puts; no full-chain or full-state rewrite (S3-P09) |
| Config surface | `storage.engine` (`"rocksdb"` default; `"leveldb"` transitional until S3-P08, then removed), `storage.path` **wired for real** (default `./data/rocksdb`); legacy `<exe_dir>/blockchain_db_{port}` detected for auto-migration (S3-P08) |
| Derived data | receipts, VM codes and `total_work` remain **derived** (rebuild-from-chain, invariant #1); not persisted in Stage 3 |
| Pin policy | `rocksdb = "=0.25.0"` — version resolved 2026-10-30 in S3-P04 against the then-current stable `rust-rocksdb` (recorded here and in AGENTS.md §Stage 3 Pin Policy); update path = SCIP after mainnet freeze |

### Column families

| CF | Key | Value | Notes |
|---|---|---|---|
| `meta` | `schema_version`, `tip_height`, `tip_hash`, `difficulty`, `chain_id` (name keys) | version `u32` BE / height `u64` BE / hash bytes / difficulty bytes / chain id bytes | replaces top-level `difficulty` blob; owns `m/schema_version` (ROADMAP3) |
| `blocks` | `height: u64 BE` → canonical block bytes; `hash: [u8;32]` → height `u64 BE` (index sub-keyspace) | block / height | replaces the `chain` blob; height key order == insertion order |
| `state` | address (UTF-8) | canonical `AccountState` bytes | replaces `balances` blob; O(1) `address → balance` (ROADMAP3 index — already the natural access path) |
| `transactions` | `txid: [u8;32]` (raw + index sub-keys) | `(height, tx_index)` + raw tx bytes | enables O(1) `txid → block` (replaces linear scan in `chain_has_tx`) |
| `contract_storage` | `address ‖ slot_key` | value bytes | replaces the `contract_storage` blob; plus the S3-P09 cache sub-keyspace `0x02 ‖ address → storage_root [u8;32]` (tagged; invalidated on every slot/account write — the consensus root stays in `AccountState.storage_root`) |
| `state_history` | `height: u64 BE ‖ address` | pre-block `AccountState` snapshot (canonical bytes) | written on adopt; **pruned** by height window (ADR-0025); powers archival queries and future expiry research |
| `mempool` | `sender ‖ nonce: u64 BE` | raw tx bytes | prefix-iterate per sender (no full-DB scan); **deleted** on mine/confirm — closes the Stage 1 leak |

### Deviations from the ROADMAP3 CF list (explicit, FBP precedent)

1. **No `nonces` CF** — nonce lives inside `AccountState` in the `state`
   CF; a separate CF would duplicate consensus state and risk divergence.
2. **No `peers` CF** — peer/ban state is the Stage 2 `network.json`
   subsystem (`strangecoin-net::peer::store`); moving it into RocksDB is
   not a Stage 3 task and provides no DoD coverage.
3. **Added `state_history`** — required to make pruning (ADR-0025)
   meaningful at all: the legacy schema stores current-state only, so
   EIP-4444-analog pruning would be a no-op without a historical
   sub-space.
4. **`chain` renamed to `blocks`** with per-height keys + hash index —
   ROADMAP3's name kept in spirit; the blob layout is explicitly
   rejected (write amplification).

## Consequences

### Positive

- **Write amplification drops from O(chain) to O(changed)** per block —
  the single largest pathology of the legacy schema; required before any
  meaningful chain length on disk.
- **O(1) lookups** for `txid → block`, `block hash → height`,
  `address → balance` (state CF), `contract address → slots` — linear
  scans (`chain_has_tx`, `block_by_hash`) are deleted.
- **Mempool lifecycle closes**: prefix-iterate per sender, delete on
  mine — the Stage 1 "stale txs accumulate forever" leak dies here.
- **Versioned upgrades**: `schema_version` + fail-closed guard replaces
  open-time hacks; future layout changes have a real migration rail.
- **One fewer lock level**: thread-safe `rocksdb::DB` removes the
  innermost `Mutex` from the monolith hierarchy.
- **Operational tooling**: RocksDB ships `ldb`/`sst_dump` inspection,
  block-based compaction tuning, snapshots — none of which exist for
  `rusty-leveldb` (ADR-0008 operational-tooling gap, now concretized).
- **Column-family isolation**: mempool churn compacts separately from
  chain data; `state_history` compaction/pruning (ADR-0025) does not
  touch consensus-critical CFs.

### Negative

- **C++ build dependency** on every platform (cc-rs); Windows requires
  the msys64 host preamble (AGENTS.md Common Gotchas); cold builds take
  minutes. Accepted — ADR-0008 already weighed this against redb.
- **Multi-CF backup/restore is not a single file copy** — operational
  procedure must use RocksDB checkpoint APIs or `ldb` bulk dump;
  snapshot files (ADR-0026) become the *portable* state export, which
  is the intended division of labor.
- **`state_history` grows with chain length** on archival nodes —
  bounded on full nodes by the ADR-0025 height window; archival growth
  is an accepted operator choice.
- **Migration complexity**: legacy blob layout → per-block layout is a
  *format conversion*, not a byte copy (S3-P08); rollback keeps the
  legacy directory as `.bak` (ADR-0008 rollback capability).
- **Binary size** grows with the RocksDB static link (~2–4 MB, ADR-0008
  estimate carried over).

### Neutral

- **Storage is an implementation detail, not consensus**: no SCIP is
  required for this schema itself. However, *future* consensus-relevant
  behaviors that ride on it (state expiry, receipts prune) are declared
  SCIP-gated now (ADR-0025) so the rail exists before mainnet freeze.
- **`strangecoin-storage` → `strangecoin-core` dependency is allowed**
  (core is pure, 0 I/O; snapshot/witness modules need `AccountState`
  serialization and SMT root recomputation). The reverse direction
  stays forbidden; the monolith depends on both.
- **`storage.engine` is transitional**: after S3-P08 deletes
  `rusty-leveldb`, the flag collapses to a single valid value and is
  removed in the same cleanup window (Changelog 3.0.0 breaking list).
- **Determinism**: key encoding is pure; nothing in the schema reads
  clocks or RNG. Height-window triggers (pruning, snapshot cadence)
  take the tip height as a parameter (Stage 2 `tick_at` pattern).

## Alternatives Considered

### Alternative 1: Single column family + `KeyPrefix` byte tags

- Pros: one CF to open/backup/checkpoint; simpler `open` path; prefix
  scans can span logical spaces in one iterator.
- Cons: one shared LSM compacts mempool churn together with chain data
  (write-amplification returns under mixed load); prefix-scan cost is
  paid over the whole keyspace index; per-space tuning (compression,
  bloom filters) is impossible. RocksDB CFs exist precisely for this
  workload split (Bitcoin Core, reth, FoundationDB-style separation).
- Why not chosen: compaction isolation and per-space tuning are core
  reasons to move to RocksDB at all.

### Alternative 2: Keep the JSON blob schema on top of RocksDB

- Pros: smallest possible diff; `migrations.rs` would be a byte copy.
- Cons: retains O(chain) write amplification — the migration would fix
  the engine but not the disease; no indices, no mempool delete, no
  versioning; ROADMAP3 Этап 3 tasks (schema.rs, indices, batch
  validation) all become no-ops. The DoD item "RocksDB migration
  завершена" would be technically green while every Stage 3 performance
  goal stays unreachable.
- Why not chosen: the point of Stage 3 is the schema, not the logo on
  the storage engine.

### Alternative 3: Persist the Sparse Merkle trie nodes in DB

- Pros: incremental `state_root` (no full HashMap recompute per block);
  natural substrate for Verkle migration and wire witnesses.
- Cons: large consensus-adjacent change: invariant #1 (rebuild-from-
  chain wins) semantics must be re-derived; bug surface moves into
  trie-node persistence; not required by any ROADMAP3 Этап 3 DoD item
  (light-client DoD is satisfied by witness verification, S3-P11);
  premature before the Verkle SCIP (ADR-0006 amendment) decides the
  trie's future at all.
- Why not chosen: scope and risk; recorded as a residual (persistent
  SMT) in `docs/stage3/RESIDUAL_RISKS_STAGE4_PLUS.md` (S3-P14).

### Alternative 4: redb / sled (revisit ADR-0008)

- Pros/Cons: identical to ADR-0008 §Alternatives (redb: less
  battle-tested at high write throughput, no CF model of this shape;
  sled: stalled maintenance).
- Why not chosen: ADR-0008 remains Accepted; this ADR does not reopen
  the engine choice, only its schema. Revisit trigger unchanged: a
  pure-Rust embedded engine may return for *embedded light-client* use
  cases in Stage 5+.

### Alternative 5: Expose the raw DB handle to the monolith

- Pros: no trait indirection; fastest possible bring-up.
- Cons: ADR-0008 explicitly rejected it ("no direct DB handle
  exposure"); the monolith would hard-code `rocksdb` types everywhere,
  making the engine untestable in-memory and re-creating the Stage 1
  `Arc<Mutex<DB>>` coupling.
- Why not chosen: the trait is the migration and testability rail;
  in-memory mock engines (S3-P04) depend on it.

## Related

- `docs/ADR/0008-rocksdb-plan.md` — Accepted engine decision (RocksDB vs
  redb/sled/leveldb); this ADR **amends** its §Decision with the
  concrete schema and binds the deferred "trait defined in Stage 3" item
- `docs/ADR/0025-state-pruning-strategy.md` (S3-P02) — consumes
  `state_history`; defines what pruning may delete
- `docs/ADR/0026-snapshot-sync-format.md` (S3-P03) — portable state
  export complements multi-CF backup
- ROADMAP3 «Этап 3» — CF list, `schema.rs`, `migrations.rs`,
  `current_schema_version`, indices, crash-recovery (deviations above)
- ARCHITECT3 §3.4 (state_cache as sole read path), §3.7 (storage/
  pruning/snapshot), §10.5 (strangler Stage 3)
- Invariant #1 (rebuild-from-chain) — `docs/stage2/INVARIANTS_ENFORCED.md`;
  preserved by keeping receipts/codes/total_work derived
- Stage 2 residuals — `docs/stage2/RESIDUAL_RISKS_STAGE3_PLUS.md` §1
  (RocksDB crash-recovery semantics risk → S3-P10 crash suite)
- Stage 3 prompts: S3-P04 (crate + trait), S3-P05 (`schema.rs`),
  S3-P06 (`RocksDbEngine` + pin resolution), S3-P07 (monolith
  migration + config wiring), S3-P08 (`migrations.rs` + leveldb
  removal), S3-P09 (indices), S3-P10 (batch/crash/LRU)
- Windows host preamble (AGENTS.md) — rocksdb C++ build follows the
  blake3/secp256k1/wasmtime cc-rs precedent

## Renumbering note

ROADMAP3 originally planned the Stage 3 ADR block as ADR-0020..0022
(RocksDB vs redb / state pruning / snapshot sync). Stage 2 occupied
ADR-0020..0023, and the "RocksDB vs redb" question was already answered
by the earlier ADR-0008 (Accepted). Stage 3 therefore renumbers to
ADR-0024..0026: this ADR (schema, amending ADR-0008), ADR-0025
(pruning), ADR-0026 (snapshot format). The decision is recorded in
`analytics/prompt-stage3.md` §0.1/§2.1 and the S3-P01 commit message.
