//! Pure mempool rules (S5-core-P04/ADR-0040, S5-core-P05/ADR-0041).
//!
//! The node owns the actual pools; this module keeps the consensus-adjacent
//! pure parts in the 0-I/O core: the sealed-envelope codec, AEAD seal/open,
//! the reveal verification used by the state transition, and the UserOperation
//! codec/admission rules ([`crate::aa`] + [`userop`]).
//!
//! [`MempoolTrait`] is the common contract introduced by ADR-0041: the plain
//! transaction pool, the sealed pool and the UserOperation pool all implement
//! it with their own `Context`/`Error` types, so the separate UserOp pool stays
//! isolated from the transaction pool (candidate invariant #32).

pub mod encrypted;
pub mod userop;

/// Common contract of all three pools. Associated types keep node-only error
/// and context types out of the pure core.
pub trait MempoolTrait {
    type Item;
    type Id: Ord;
    type Outcome;
    type Error;
    type Context;

    fn insert(
        &mut self,
        item: Self::Item,
        context: &Self::Context,
    ) -> Result<Self::Outcome, Self::Error>;
    fn get_pending(&self, max_count: usize) -> Vec<Self::Item>;
    fn remove(&mut self, id: &Self::Id) -> bool;
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn contains(&self, id: &Self::Id) -> bool;
}

#[cfg(test)]
mod tests {
    use super::MempoolTrait;
    use std::collections::BTreeMap;

    struct TestPool(BTreeMap<u64, u64>);

    impl MempoolTrait for TestPool {
        type Item = u64;
        type Id = u64;
        type Outcome = ();
        type Error = ();
        type Context = ();

        fn insert(&mut self, item: u64, _: &()) -> Result<(), ()> {
            self.0.insert(item, item);
            Ok(())
        }
        fn get_pending(&self, max_count: usize) -> Vec<u64> {
            self.0.values().take(max_count).copied().collect()
        }
        fn remove(&mut self, id: &u64) -> bool {
            self.0.remove(id).is_some()
        }
        fn len(&self) -> usize {
            self.0.len()
        }
        fn contains(&self, id: &u64) -> bool {
            self.0.contains_key(id)
        }
    }

    #[test]
    fn mempool_trait_contract_is_usable_in_core() {
        let mut pool = TestPool(BTreeMap::new());
        assert!(pool.is_empty());
        pool.insert(2, &()).unwrap();
        pool.insert(1, &()).unwrap();
        assert_eq!(pool.get_pending(2), vec![1, 2]);
        assert!(pool.contains(&1));
        assert!(pool.remove(&1));
        assert_eq!(pool.len(), 1);
    }
}
