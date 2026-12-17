//! Pure mempool rules (S5-core-P04, ADR-0040).
//!
//! The node owns the actual pools; this module keeps the consensus-adjacent
//! pure parts in the 0-I/O core: the sealed-envelope codec, AEAD seal/open
//! and the reveal verification used by the state transition.

pub mod encrypted;
