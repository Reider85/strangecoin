//! Node-side state-witness source (S4-res-P02, ADR-0024 Amendment D).
//!
//! A full node answers `GET_WITNESS` with the canonical v1 witness for a
//! known block hash. Building a deep-history witness can require an O(height)
//! replay, so an optional in-memory LRU caches already-built bodies. The key
//! is the block hash (content-addressed): a cached body is byte-identical to
//! the freshly built one, and eviction only costs rebuild time — it can never
//! change a verification result.

use crate::blockchain::BlockchainFacade;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use strangecoin_core::{serialize_state_witness, serialize_state_witness_v2};
use strangecoin_net::protocol::witness::MAX_WITNESS_WIRE_LEN;
use strangecoin_net::witness::WitnessSource;

/// Capacity-bounded witness body cache; `capacity == 0` is a pass-through.
/// No clock/RNG: hit/miss/eviction is a pure function of the key sequence.
pub struct WitnessCache {
    inner: Mutex<Option<LruCache<[u8; 32], Vec<u8>>>>,
}

impl WitnessCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(NonZeroUsize::new(capacity).map(LruCache::new)),
        }
    }

    pub fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        self.inner.lock().ok()?.as_mut()?.get(key).cloned()
    }

    pub fn put(&self, key: [u8; 32], value: Vec<u8>) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(cache) = guard.as_mut() {
                cache.put(key, value);
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner
            .lock()
            .map(|guard| guard.as_ref().map_or(0, |cache| cache.len()))
            .unwrap_or(0)
    }
}

pub struct NodeWitnessSource {
    blockchain: Arc<BlockchainFacade>,
    cache: WitnessCache,
    /// S4-res-P03: versioned bodies must never be served from the v1 cache —
    /// a v2 peer needs storage proofs and code preimages, a v1 peer must keep
    /// receiving the byte-stable v1 encoding.
    cache_v2: WitnessCache,
}

impl NodeWitnessSource {
    pub fn new(blockchain: Arc<BlockchainFacade>, capacity: usize) -> Self {
        Self {
            blockchain,
            cache: WitnessCache::new(capacity),
            cache_v2: WitnessCache::new(capacity),
        }
    }
}

impl WitnessSource for NodeWitnessSource {
    fn witness_bytes(&self, block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        if let Some(bytes) = self.cache.get(block_hash) {
            return Some(bytes);
        }
        let hash_hex = hex::encode(block_hash);
        let block = self.blockchain.block_by_hash(&hash_hex)?;
        if block.hash != hash_hex {
            return None;
        }
        let witness = self.blockchain.build_witness_for_block(block.index).ok()?;
        let bytes = serialize_state_witness(&witness);
        if bytes.is_empty() || bytes.len() > MAX_WITNESS_WIRE_LEN {
            return None;
        }
        self.cache.put(*block_hash, bytes.clone());
        Some(bytes)
    }

    fn witness_v2_bytes(&self, block_hash: &[u8; 32]) -> Option<Vec<u8>> {
        if let Some(bytes) = self.cache_v2.get(block_hash) {
            return Some(bytes);
        }
        let hash_hex = hex::encode(block_hash);
        let block = self.blockchain.block_by_hash(&hash_hex)?;
        if block.hash != hash_hex {
            return None;
        }
        let witness = self
            .blockchain
            .build_witness_v2_for_block(block.index)
            .ok()?;
        let bytes = serialize_state_witness_v2(&witness);
        if bytes.first().copied() != Some(2)
            || bytes.is_empty()
            || bytes.len() > MAX_WITNESS_WIRE_LEN
        {
            return None;
        }
        self.cache_v2.put(*block_hash, bytes.clone());
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_zero_is_pass_through() {
        let cache = WitnessCache::new(0);
        cache.put([1u8; 32], b"a".to_vec());
        assert_eq!(cache.get(&[1u8; 32]), None);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn cache_hit_and_deterministic_eviction() {
        let cache = WitnessCache::new(2);
        cache.put([1u8; 32], b"a".to_vec());
        cache.put([2u8; 32], b"b".to_vec());
        assert_eq!(cache.get(&[1u8; 32]), Some(b"a".to_vec()));
        cache.put([3u8; 32], b"c".to_vec());
        // [1] was just used, so [2] is the least-recently-used entry.
        assert_eq!(cache.get(&[2u8; 32]), None);
        assert_eq!(cache.get(&[1u8; 32]), Some(b"a".to_vec()));
        assert_eq!(cache.get(&[3u8; 32]), Some(b"c".to_vec()));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn eviction_does_not_change_witness_bytes() {
        let cache = WitnessCache::new(1);
        let body = serialize_state_witness(&strangecoin_core::StateWitness {
            pre_state_root: [7u8; 32],
            proofs: Default::default(),
        });
        cache.put([1u8; 32], body.clone());
        assert_eq!(cache.get(&[1u8; 32]), Some(body.clone()));
        cache.put([2u8; 32], body.clone());
        assert_eq!(cache.get(&[1u8; 32]), None);
        assert_eq!(cache.get(&[2u8; 32]), Some(body));
    }
}
