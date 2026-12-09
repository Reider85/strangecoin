//! Strangecoin indexer (S4-core-P07, ADR-0024 Amendment B).
//!
//! Derived-data index over the node's EventBus: normalized blocks, txs,
//! contract events and agent activity (ACP messages, one-signature batches,
//! faucet fundings) in a **separate** RocksDB, with reorg rollback and a
//! GraphQL query/subscription surface.
//!
//! Strangler boundary: this crate depends only on pure core, the storage
//! engine, and the API-layer record types. The node bridges `NodeEvent` into
//! [`service::IndexerEvent`] and supplies a [`chain::IndexerChainView`] adapter
//! over `BlockchainFacade`. No wall clock, no RNG — every ordering is by
//! height/sequence (V-21).

pub mod chain;
pub mod graphql;
pub mod model;
pub mod schema;
pub mod service;
pub mod store;
pub mod subgraph;

pub use chain::IndexerChainView;
pub use graphql::{IndexerSchema, IndexerSchemaData};
pub use model::{ActivityRecord, BlockRecord, EventRecord, LifecycleRecord, TxRecord};
pub use service::{AcpActivity, IndexerEvent, IndexerOptions, IndexerService};
pub use store::{IndexerActivityClient, IndexerError, IndexerEventClient, IndexerStore};
pub use subgraph::{FieldSource, MappingRule, SubgraphError, SubgraphMappingFile};
