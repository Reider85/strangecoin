//! ACP production adapters (AI-P08): real on-chain settlement and the
//! height-sweep timeout refund. Bridges net-crate seams to the node facade.

pub mod settlement;

#[cfg(feature = "indexer")]
pub mod lifecycle_notifier;

pub use settlement::{RealEscrowVault, UnconfiguredEscrowVault};
