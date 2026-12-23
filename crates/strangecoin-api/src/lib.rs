//! Strangecoin API - Agent-Native JSON-RPC Surface
//!
//! This crate provides a JSON-RPC 2.0 interface for agent operations,
//! implementing the agent_* methods specified in AI-P04.
//!
//! # Architecture
//!
//! - **JSON-RPC Server**: HTTP server using axum framework
//! - **Session Management**: Agent session lifecycle and authentication
//! - **Agent Methods**: Implementation of agent_* JSON-RPC methods
//! - **Integration**: Seamless integration with existing BlockchainFacade
//!
//! # Features
//!
//! - Session-based authentication with nonce validation
//! - Agent transaction batching and sponsorship
//! - Activity tracking and monitoring
//! - Permission-based access control
//!
//! # Usage
//!
//! ```no_run
//! use strangecoin_api::{ServerConfig, AgentApiServer};
//!
//! #[tokio::main]
//! async fn main() {
//!     let config = ServerConfig::default();
//!     let server = AgentApiServer::new(config).await.unwrap();
//!     server.serve().await.unwrap();
//! }
//! ```

//! S4-core-P01 adds `eth_*`/`sc_*` over the same JSON-RPC 2.0 shape: a
//! pure translation layer over [`backend::ChainBackend`], HTTP + WebSocket
//! transports, deterministic token-bucket limits and typed honest errors.

pub mod acp_relay;
pub mod activity;
pub mod auth;
pub mod backend;
pub mod context;
pub mod error;
pub mod eth;
pub mod event_index;
#[cfg(feature = "explorer")]
pub mod explorer;
pub mod methods;
pub mod paymaster;
pub mod rate_limit;
pub mod sc;
pub mod server;
pub mod session;
pub mod ws;

/// Re-export for consumers testing the axum router in-process.
pub use axum;

/// Upper bound on a raw signed transaction submitted via
/// `eth_sendRawTransaction` (fail-closed before any allocation/VM work).
pub const MAX_RAW_TX_BYTES: usize = 64 * 1024;

pub use acp_relay::{
    relay_error, AcpCaller, AcpRelay, AcpRelayError, AcpRelayOutcome, AcpSessionGate,
    UnavailableRelay, MAX_ACP_RELAY_BYTES,
};
pub use activity::{ActivityIndex, ActivityQuery, ActivityRecord, UnavailableIndex};
pub use auth::{AgentAuth, SessionToken};
pub use backend::{
    AgentBackend, ChainBackend, ChainEvent, ConfirmedTx, EmissionInfo, MockBackend,
    MockChainBackend, PaymasterPolicyView, SimOutcome, TxConfirmation, TxRecord,
};
pub use context::{
    derive_session_subkey, far_future_datetime, subkey_address, ApiContext, BatchRecord,
    BatchStore, ChallengeRecord, ChallengeSink, ChallengeStore, HeightNow, InMemoryBatchStore,
    InMemoryChallengeSink, SignerMode,
};
pub use error::{AgentError, AgentResult, RpcError, RpcResult};
pub use event_index::{EventLogIndex, EventPage, EventQuery, IndexedLog, UnavailableEventIndex};
pub use rate_limit::{TokenBucketConfig, TokenBucketRateLimiter};
pub use server::{
    AgentApiServer, JsonRpcServer, RequestMetrics, RpcServerConfig, RpcState, ServerConfig,
    ServerState,
};
pub use session::{AgentSession, AgentSessionManager, AgentSessionStore};

// Re-export commonly used types
pub use strangecoin_core::{types::*, Transaction};
pub use uuid::Uuid;
