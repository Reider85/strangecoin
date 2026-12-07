//! Strangecoin storage crate (Stage 3, strangler pattern — S3-P04).
//!
//! This crate owns everything below the monolith's persistence edge:
//!
//! - [`engine`] — the `StorageEngine` trait: an engine-agnostic contract over
//!   seven column families (get/put/delete/atomic `write_batch`/sorted
//!   `iterate_prefix`/flush), plus `StorageError`. Defined per
//!   `docs/ADR/0024-storage-schema-and-engine.md` (which amends the engine
//!   decision of `docs/ADR/0008-rocksdb-plan.md`); the raw DB handle never
//!   leaves this crate.
//! - [`cache`] (S3-P10) — [`CachedEngine`], a capacity-bounded LRU decorator
//!   for `Cf::Blocks` / `Cf::Transactions` point reads (state CF stays out:
//!   the monolith `StateCache` already holds the full current state in RAM).
//! - [`schema`] — pure key-encoding functions and schema versioning
//!   (S3-P05): [`schema::SCHEMA_VERSION`], [`schema::KeyPrefix`] tags for
//!   index sub-keyspaces, per-CF key constructors (big-endian heights /
//!   nonces) and their decoders, plus the S3-P09 index-entry value codec
//!   (`txid → (height, tx_index)`). Pure byte functions — no I/O, no clock,
//!   no RNG; key *structure* only, values stay opaque bytes.
//! - [`pruning`] (S3-P12) — the ADR-0025 height-window sweep over
//!   `state_history`: [`pruning::sweep`] + the stateless
//!   [`pruning::should_sweep`] trigger, archival-mode bypass, and the
//!   touch-tracking expiry markers prepared for the future state-expiry
//!   SCIP. Height arithmetic only — no clock, no RNG.
//! - [`snapshot`] (S3-P13) — the ADR-0026 file format: [`snapshot::export`],
//!   [`snapshot::verify_file`] (4-step commitment verification), and
//!   [`snapshot::import`] (atomic state + tip-block bootstrap with
//!   `chain_base_height`). Sorted body, blake3 trailer, no clock/RNG.
//! - [`rocks`] (S3-P06, feature `rocksdb`) — [`RocksDbEngine`], the
//!   production backend: open with all seven ADR-0024 column families,
//!   fail-closed schema-version guard, atomic `WriteBatch`, sorted prefix
//!   iteration, all-CF flush.
//!
//! Division of labor (ADR-0024 §Decision "Values"): the engine stores
//! **opaque bytes**. Encoding/decoding of consensus types (`Block`,
//! `AccountState`, `Transaction`) stays at the monolith edge (S3-P07), so
//! this crate never needs to know the canonical wire format. The crate may
//! depend on `strangecoin-core` (pure, 0 I/O) for the snapshot (S3-P13) and
//! witness (S3-P11) modules; the reverse dependency is forbidden.
//!
//! No LevelDB code lives here: the S3-P08 one-shot LevelDB → RocksDB
//! conversion is at the monolith edge (`src/storage/migrations.rs`,
//! write side); BF-S3-P01 moved the legacy reader to dev-only tooling
//! (`tests/common/legacy_reader.rs` + the `migrate-leveldb` example).
//! This crate only receives the already-decoded snapshot as opaque
//! `WriteBatchOp`s.

pub mod cache;
pub mod engine;
pub mod pruning;
#[cfg(feature = "rocksdb")]
pub mod rocks;
pub mod schema;
pub mod snapshot;

pub use cache::CachedEngine;
pub use engine::{CacheStats, Cf, KvPair, StorageEngine, StorageError, WriteBatchOp};
pub use pruning::{should_sweep, sweep, PruneReport, PruningConfig};
#[cfg(feature = "rocksdb")]
pub use rocks::RocksDbEngine;
pub use schema::{
    block_by_height_key, block_hash_index_key, contract_storage_key, contract_storage_root_key,
    decode_block_height_key, decode_expiry_marker_key, decode_expiry_marker_value,
    decode_mempool_key, decode_schema_version, decode_state_history_key, decode_tx_index_value,
    encode_expiry_marker_value, encode_schema_version, encode_tx_index_value, expiry_marker_key,
    mempool_key, mempool_sender_prefix, meta_key, state_history_key, state_key, tx_index_key,
    tx_raw_key, KeyPrefix, LEGACY_SCHEMA_VERSION_V1, META_CHAIN_BASE, META_CHAIN_ID,
    META_DIFFICULTY, META_SCHEMA_VERSION, META_TIP_HASH, META_TIP_HEIGHT, SCHEMA_VERSION,
};
pub use snapshot::{
    build_snapshot_bytes, default_filename, export, import, import_bytes, verify_bytes,
    verify_file, SnapshotError, SnapshotHeader, SNAPSHOT_FORMAT_VERSION, SNAPSHOT_MAGIC,
};
