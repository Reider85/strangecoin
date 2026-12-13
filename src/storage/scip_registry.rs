//! SCIP activation registry persistence (S5-core-P01, ADR-0037).
//!
//! The registry is node state, not consensus state: it lives in the `meta`
//! CF as ONE versioned, canonically ordered binary value under
//! `meta_key("scip/registry")`, written in the same atomic `WriteBatch` as
//! the block/state/meta-tip update (`state_cache::save_state_engine`). Core
//! stays 0 I/O; on restart the node loads this record and re-derives any
//! windows the chain can still prove (`governance::registry_for_chain`).
//!
//! Wire layout (all integers BE, no padding):
//! `[version:u8][activation_count:u32][record:16]*N][window_count:u32]
//!  [window_index:u64][scip_count:u32][scip_id:u32][support_work:32]
//!  [total_work:32][blocks:u32]...`

use crate::error::StrangecoinError;
use crate::storage::meta_key;
use strangecoin_core::consensus::{u256_from_bytes, u256_to_bytes};
use strangecoin_core::governance::{ActivationRecord, ActivationRegistry, ScipId, WindowTally};
use strangecoin_storage::{Cf, StorageEngine, WriteBatchOp};

pub const META_SCIP_REGISTRY: &str = "scip/registry";
const REGISTRY_FORMAT_VERSION: u8 = 1;

fn corrupt(msg: &'static str) -> StrangecoinError {
    StrangecoinError::Storage(strangecoin_storage::StorageError::Corrupt(msg))
}

pub fn encode(registry: &ActivationRegistry) -> Vec<u8> {
    let mut out = vec![REGISTRY_FORMAT_VERSION];
    out.extend_from_slice(&(registry.activations.len() as u32).to_be_bytes());
    for record in &registry.activations {
        out.extend_from_slice(&record.scip_id.to_be_bytes());
        out.extend_from_slice(&record.consensus_version.to_be_bytes());
        out.extend_from_slice(&record.activation_height.to_be_bytes());
    }
    out.extend_from_slice(&(registry.closed_windows.len() as u32).to_be_bytes());
    for (index, tallies) in &registry.closed_windows {
        out.extend_from_slice(&index.to_be_bytes());
        out.extend_from_slice(&(tallies.len() as u32).to_be_bytes());
        for (id, tally) in tallies {
            out.extend_from_slice(&id.to_be_bytes());
            out.extend_from_slice(&u256_to_bytes(tally.support_work));
            out.extend_from_slice(&u256_to_bytes(tally.total_work));
            out.extend_from_slice(&tally.blocks.to_be_bytes());
        }
    }
    out
}

fn take<'a>(bytes: &'a [u8], offset: &mut usize, n: usize) -> Result<&'a [u8], StrangecoinError> {
    let end = offset
        .checked_add(n)
        .ok_or_else(|| corrupt("scip registry length"))?;
    let slice = bytes
        .get(*offset..end)
        .ok_or_else(|| corrupt("scip registry truncated"))?;
    *offset = end;
    Ok(slice)
}

pub fn decode(bytes: &[u8]) -> Result<ActivationRegistry, StrangecoinError> {
    let mut offset = 0usize;
    if take(bytes, &mut offset, 1)?[0] != REGISTRY_FORMAT_VERSION {
        return Err(corrupt("scip registry version"));
    }
    let activation_count = u32::from_be_bytes(
        take(bytes, &mut offset, 4)?
            .try_into()
            .map_err(|_| corrupt("scip registry activation count"))?,
    ) as usize;
    let mut activations = Vec::with_capacity(activation_count.min(4096));
    for _ in 0..activation_count {
        let id = u32::from_be_bytes(
            take(bytes, &mut offset, 4)?
                .try_into()
                .map_err(|_| corrupt("scip registry id"))?,
        );
        let version = u32::from_be_bytes(
            take(bytes, &mut offset, 4)?
                .try_into()
                .map_err(|_| corrupt("scip registry version field"))?,
        );
        let height = u64::from_be_bytes(
            take(bytes, &mut offset, 8)?
                .try_into()
                .map_err(|_| corrupt("scip registry activation height"))?,
        );
        activations.push(ActivationRecord {
            scip_id: id,
            consensus_version: version,
            activation_height: height,
        });
    }
    let window_count = u32::from_be_bytes(
        take(bytes, &mut offset, 4)?
            .try_into()
            .map_err(|_| corrupt("scip registry window count"))?,
    ) as usize;
    let mut closed_windows = std::collections::BTreeMap::new();
    for _ in 0..window_count {
        let index = u64::from_be_bytes(
            take(bytes, &mut offset, 8)?
                .try_into()
                .map_err(|_| corrupt("scip registry window index"))?,
        );
        let tally_count = u32::from_be_bytes(
            take(bytes, &mut offset, 4)?
                .try_into()
                .map_err(|_| corrupt("scip registry tally count"))?,
        ) as usize;
        let mut tallies = std::collections::BTreeMap::new();
        for _ in 0..tally_count {
            let id: ScipId = u32::from_be_bytes(
                take(bytes, &mut offset, 4)?
                    .try_into()
                    .map_err(|_| corrupt("scip registry tally id"))?,
            );
            let support = u256_from_bytes(
                &take(bytes, &mut offset, 32)?
                    .try_into()
                    .map_err(|_| corrupt("scip registry support work"))?,
            );
            let total = u256_from_bytes(
                &take(bytes, &mut offset, 32)?
                    .try_into()
                    .map_err(|_| corrupt("scip registry total work"))?,
            );
            let blocks = u32::from_be_bytes(
                take(bytes, &mut offset, 4)?
                    .try_into()
                    .map_err(|_| corrupt("scip registry tally blocks"))?,
            );
            tallies.insert(
                id,
                WindowTally {
                    support_work: support,
                    total_work: total,
                    blocks,
                },
            );
        }
        closed_windows.insert(index, tallies);
    }
    if offset != bytes.len() {
        return Err(corrupt("scip registry trailing bytes"));
    }
    Ok(ActivationRegistry {
        activations,
        closed_windows,
    })
}

pub fn load(engine: &dyn StorageEngine) -> Result<ActivationRegistry, StrangecoinError> {
    match engine.get(Cf::Meta, &meta_key(META_SCIP_REGISTRY))? {
        None => Ok(ActivationRegistry::default()),
        Some(bytes) => decode(&bytes),
    }
}

/// Ops for the same atomic batch that persists the block and meta tip.
pub fn write_ops(registry: &ActivationRegistry) -> Vec<WriteBatchOp> {
    vec![WriteBatchOp::Put {
        cf: Cf::Meta,
        key: meta_key(META_SCIP_REGISTRY),
        value: encode(registry),
    }]
}

/// Standalone write for the CLI devnet override (the node is not running and
/// owns no block batch at that moment; the write is still one atomic batch).
pub fn put(
    engine: &dyn StorageEngine,
    registry: &ActivationRegistry,
) -> Result<(), StrangecoinError> {
    engine.write_batch(write_ops(registry))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn registry_roundtrip_is_byte_deterministic() {
        let mut tallies = BTreeMap::new();
        tallies.insert(
            3u32,
            WindowTally {
                support_work: [1, 2, 3, 4],
                total_work: [u64::MAX; 4],
                blocks: 2016,
            },
        );
        let mut registry = ActivationRegistry::default();
        registry.closed_windows.insert(0, tallies);
        registry
            .register(ActivationRecord {
                scip_id: 3,
                consensus_version: 2,
                activation_height: 4032,
            })
            .unwrap();
        let encoded = encode(&registry);
        assert_eq!(encoded, encode(&registry));
        assert_eq!(decode(&encoded).unwrap(), registry);
        assert_eq!(encode(&decode(&encoded).unwrap()), encoded);
    }

    #[test]
    fn malformed_registry_is_rejected() {
        let registry = ActivationRegistry::default();
        let mut bytes = encode(&registry);
        bytes.push(0);
        assert!(decode(&bytes).is_err());
        bytes[0] = REGISTRY_FORMAT_VERSION + 1;
        assert!(decode(&bytes).is_err());
        assert!(decode(&[]).is_err());
    }
}
