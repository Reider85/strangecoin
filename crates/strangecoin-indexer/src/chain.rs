//! Chain view seam: the indexer never imports monolith/network types.
//! The node supplies an adapter over `BlockchainFacade`.

use strangecoin_core::types::Block;
use strangecoin_core::vm::Receipt;

pub trait IndexerChainView: Send + Sync {
    fn tip_height(&self) -> Option<u64>;
    fn block_at(&self, height: u64) -> Option<Block>;
    fn block_by_hash(&self, hash: &str) -> Option<Block>;
    /// Receipts are derived data; the facade only exposes the latest block's
    /// receipts, so event rows are committed while that block is the tip.
    fn tip_receipts(&self) -> Vec<Receipt>;
}
