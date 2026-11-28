//! One-shot v1 → v2 account value rewrite (BF-S3-P02, ADR-0024
//! Amendment A). Kept at the monolith edge: the storage crate deals in
//! opaque bytes and must not learn a value's JSON shape.
//!
//! `RocksDbEngine::open` accepts v1 only as a *readable* legacy version;
//! this module converts every account value in `state`/`state_history`
//! from flat JSON to the canonical binary codec and flips
//! `meta.schema_version` to 2 in the **same atomic batch**. A crash before
//! the batch leaves the version at 1 and the rewrite is retried on the
//! next open; a crash after it leaves a fully converted database.

use strangecoin_storage::{
    decode_schema_version, encode_schema_version, meta_key, Cf, KeyPrefix, StorageEngine,
    StorageError, WriteBatchOp, LEGACY_SCHEMA_VERSION_V1, META_SCHEMA_VERSION, SCHEMA_VERSION,
};

use super::codec;

/// Convert a readable v1 database in place. No-op on a fresh database
/// (the open guard already initialized v2) or on an already upgraded one.
pub(crate) fn upgrade_v1_account_values(engine: &dyn StorageEngine) -> Result<(), StorageError> {
    let version = match engine.get(Cf::Meta, &meta_key(META_SCHEMA_VERSION))? {
        Some(bytes) => decode_schema_version(&bytes).ok_or(StorageError::Corrupt(
            "meta.schema_version: not a 4-byte u32",
        ))?,
        None => return Ok(()),
    };
    if version != LEGACY_SCHEMA_VERSION_V1 {
        return Ok(());
    }

    let mut ops = Vec::new();
    for cf in [Cf::State, Cf::StateHistory] {
        for (key, value) in engine.iterate_prefix(cf, b"")? {
            // S3-P12 expiry markers live in `state_history` but their value
            // is a u64 height, not an account (schema KeyPrefix 0xFF).
            if cf == Cf::StateHistory && key.first() == Some(&KeyPrefix::ExpiryMarker.byte()) {
                continue;
            }
            let account = codec::decode_account(&value)?;
            let encoded = codec::encode_account(&account);
            if encoded != value {
                ops.push(WriteBatchOp::Put {
                    cf,
                    key,
                    value: encoded,
                });
            }
        }
    }
    ops.push(WriteBatchOp::Put {
        cf: Cf::Meta,
        key: meta_key(META_SCHEMA_VERSION),
        value: encode_schema_version(SCHEMA_VERSION).to_vec(),
    });
    engine.write_batch(ops)?;
    engine.flush()?;
    Ok(())
}
