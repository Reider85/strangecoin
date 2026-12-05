//! AI-P07: root adapter that carries the AI-P06 height-based session store
//! across the strangler boundary into `strangecoin-mcp` via the neutral
//! `SessionAuthorizer` seam (ADR-0029 amendment 13). The MCP crate cannot
//! depend on `strangecoin-api` (that crate already depends on MCP).

use std::sync::Arc;

use strangecoin_api::auth::AgentAuth;
use strangecoin_api::session::AgentSessionManager;
use strangecoin_api::{AgentSessionStore, HeightNow};
use strangecoin_mcp::session::{SessionAuthorizer, SessionPermission as McpPermission};
use strangecoin_mcp::McpError;

use crate::storage::MetaSessionStore;
use crate::BlockchainFacade;

pub struct McpSessionAuthorizer {
    manager: Arc<AgentSessionManager>,
}

impl McpSessionAuthorizer {
    pub fn new(facade: Arc<BlockchainFacade>, ttl_blocks: u64) -> Self {
        let engine = facade.storage_engine();
        let height_facade = Arc::clone(&facade);
        let height_now: HeightNow =
            Arc::new(move || height_facade.tip().map(|block| block.index).unwrap_or(0));
        let manager = Arc::new(AgentSessionManager::new_height_based(
            Arc::new(MetaSessionStore::new(Arc::clone(&engine))) as Arc<dyn AgentSessionStore>,
            AgentAuth::new(),
            ttl_blocks,
            10,
            height_now,
        ));
        Self { manager }
    }

    pub fn from_manager(manager: Arc<AgentSessionManager>) -> Self {
        Self { manager }
    }
}

impl SessionAuthorizer for McpSessionAuthorizer {
    fn authorize(&self, token: &str, permission: McpPermission) -> Result<(), McpError> {
        let manager = Arc::clone(&self.manager);
        let token = token.to_string();
        let permission = match permission {
            McpPermission::SubmitTransaction => {
                strangecoin_api::session::SessionPermission::SubmitTransaction
            }
        };
        let result = std::thread::scope(move |scope| {
            scope
                .spawn(move || {
                    let runtime = match tokio::runtime::Builder::new_current_thread().build() {
                        Ok(runtime) => runtime,
                        Err(err) => return Err(McpError::Internal(err.to_string())),
                    };
                    runtime.block_on(async {
                        let session = manager.get_session(&token).await.map_err(|err| {
                            McpError::Rejected(format!("session rejected: {err}"))
                        })?;
                        if !session.has_permission(&permission) {
                            return Err(McpError::Rejected(
                                "session lacks submit_transaction permission".into(),
                            ));
                        }
                        Ok(())
                    })
                })
                .join()
                .map_err(|_| McpError::Internal("session authorization thread panicked".into()))?
        });
        result
    }
}
