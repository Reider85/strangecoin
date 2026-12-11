//! Integration tests for agent API

use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;

use strangecoin_api::{
    ActivityIndex, ActivityQuery, ActivityRecord, AgentApiServer, ServerConfig, UnavailableIndex,
};
use strangecoin_core::types::AgentId;

/// Deterministic in-memory source replacing the AI-P04 hardcoded fixture.
struct FixtureIndex;

impl ActivityIndex for FixtureIndex {
    fn activities(&self, query: &ActivityQuery) -> Result<Vec<ActivityRecord>, String> {
        let row = ActivityRecord {
            id: "row_1".into(),
            height: 5,
            seq: 0,
            kind: "acp_task".into(),
            agent_id: "02aa".into(),
            counterparty: "02bb".into(),
            txid: None,
            escrow_txid: Some("escrow".into()),
            details: json!({ "nonce": 1 }),
        };
        if query.limit == 0 {
            return Ok(Vec::new());
        }
        Ok(vec![row])
    }
}

/// BF-S4-P07: seven rows make the old `has_more: false` / `total_count = len`
/// response provably wrong when the page limit is smaller than the index.
struct BulkIndex;

impl ActivityIndex for BulkIndex {
    fn activities(&self, query: &ActivityQuery) -> Result<Vec<ActivityRecord>, String> {
        if query.limit == 0 {
            return Ok(Vec::new());
        }
        Ok((0..7)
            .map(|i| ActivityRecord {
                id: format!("row_{i}"),
                height: 10 + i,
                seq: 0,
                kind: "batch".into(),
                agent_id: "02aa".into(),
                counterparty: "02bb".into(),
                txid: None,
                escrow_txid: None,
                details: json!({ "index": i }),
            })
            .take(query.limit)
            .collect())
    }
}

#[tokio::test]
async fn test_agent_api_server_startup() {
    let config = ServerConfig {
        listen_addr: "127.0.0.1:0".parse().unwrap(), // Use random port
        ..ServerConfig::default()
    };

    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    // Test that server state is properly initialized: a freshly started
    // server holds no sessions yet (the old assertion expected a non-empty
    // store at startup, which could never pass).
    assert!(state
        .session_manager
        .list_sessions_for_agent(&AgentId([0u8; 33]))
        .await
        .unwrap()
        .is_empty());
    assert!(!state.methods.is_empty());

    // Test method registration
    assert!(state.methods.contains("agent_getSession"));
    assert!(state.methods.contains("agent_getBalance"));
    assert!(state.methods.contains("agent_sponsorTransaction"));
}

#[tokio::test]
async fn test_session_lifecycle() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![
        strangecoin_api::session::SessionPermission::ReadAccount,
        strangecoin_api::session::SessionPermission::SubmitTransaction,
    ];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    assert!(!session.session_id.is_empty());
    assert!(!session.is_expired());
    assert_eq!(session.permissions.len(), 2);

    // Get session info
    let retrieved_session = state
        .session_manager
        .get_session(&session.session_id)
        .await
        .unwrap();

    assert_eq!(retrieved_session.session_id, session.session_id);
    assert_eq!(retrieved_session.agent_id, session.agent_id);

    // Close session
    state
        .session_manager
        .close_session(&session.session_id)
        .await
        .unwrap();

    // Verify session is closed
    let result = state.session_manager.get_session(&session.session_id).await;

    assert!(result.is_err());
}

#[tokio::test]
async fn test_method_execution() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![
        strangecoin_api::session::SessionPermission::ReadAccount,
        strangecoin_api::session::SessionPermission::SubmitTransaction,
    ];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id.clone(), permissions, metadata.clone())
        .await
        .unwrap();

    // Test agent_getSession method
    let result = state
        .methods
        .execute_method("agent_getSession", &session, Some(json!({})))
        .await
        .unwrap();

    assert!(result["session_id"].is_string());
    assert!(result["agent_id"].is_string());
    assert_eq!(result["session_id"], session.session_id);

    // AI-P06: an offline server has no chain backend — fail closed instead
    // of returning the old hardcoded balance.
    let result = state
        .methods
        .execute_method("agent_getBalance", &session, Some(json!({})))
        .await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not wired"));

    // Test permission error for restricted method
    let restricted_permissions = vec![strangecoin_api::session::SessionPermission::ReadAccount];

    let restricted_session = state
        .session_manager
        .create_session(agent_id, restricted_permissions, metadata)
        .await
        .unwrap();

    let result = state
        .methods
        .execute_method(
            "agent_sponsorTransaction",
            &restricted_session,
            Some(json!({
                "beneficiary": "0x1234567890abcdef",
                "amount": "1000000"
            })),
        )
        .await;

    assert!(result.is_err());
    if let Err(e) = result {
        assert_eq!(
            e.to_string(),
            "Permission denied: Access to 'agent_sponsorTransaction' denied"
        );
    }
}

#[tokio::test]
async fn test_batch_operations() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    // ReadAccount is required for agent_getBatchStatus (permission check
    // fires before execution); SubmitTransaction/ManageBatches gate the
    // signAndSubmitBatch call below.
    let permissions = vec![
        strangecoin_api::session::SessionPermission::ReadAccount,
        strangecoin_api::session::SessionPermission::SubmitTransaction,
        strangecoin_api::session::SessionPermission::ManageBatches,
    ];

    let metadata = strangecoin_api::session::SessionMetadata {
        max_batch_size: 10,
        ..Default::default()
    };

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // Test signAndSubmitBatch method
    let batch_transactions = vec![
        json!({
            "sender": "0x1234567890abcdef",
            "receiver": "0xabcdef1234567890",
            "amount": 1000000
        }),
        json!({
            "sender": "0x1234567890abcdef",
            "receiver": "0x9876543210fedcba",
            "amount": 500000
        }),
    ];

    // No backend/signer is wired into an offline server: no fake txids.
    let result = state
        .methods
        .execute_method(
            "agent_signAndSubmitBatch",
            &session,
            Some(json!({
                "transactions": batch_transactions
            })),
        )
        .await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not wired"));

    let result = state
        .methods
        .execute_method(
            "agent_getBatchStatus",
            &session,
            Some(json!({ "batch_id": "unknown" })),
        )
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn test_sponsorship_operations() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![strangecoin_api::session::SessionPermission::SponsorTransactions];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // AI-P06: all sponsorship methods are honest Stage 5 stubs — no fake
    // sponsorship ids, txids, fees or "success" responses.
    for method in [
        "agent_sponsorTx",
        "agent_sponsorTransaction",
        "agent_getSponsorships",
        "agent_revokeSponsorship",
    ] {
        let result = state
            .methods
            .execute_method(
                method,
                &session,
                Some(json!({
                    "beneficiary": "0x1234567890abcdef",
                    "amount": "1000000",
                    "sponsorship_id": "spon_001"
                })),
            )
            .await;
        assert!(result.is_err(), "{method} must stay a typed stub");
        let err = result.unwrap_err();
        assert_eq!(err.json_rpc_code(), -32601);
        assert!(err.to_string().contains("Stage 5 paymaster"));
    }
}

#[tokio::test]
async fn test_activity_tracking() {
    let config = ServerConfig::default();
    // S4-core-P07: activity must come from a real data source, not a fixture
    // embedded in the RPC method.
    let server = AgentApiServer::new_with_activity(config, Arc::new(FixtureIndex))
        .await
        .unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![strangecoin_api::session::SessionPermission::ReadActivity];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // Test getActivity method
    let result = state
        .methods
        .execute_method(
            "agent_getActivity",
            &session,
            Some(json!({
                "limit": 10,
                "offset": 0
            })),
        )
        .await
        .unwrap();

    assert!(result["activities"].is_array());
    assert!(result["total_count"].is_number());
    assert_eq!(result["has_more"], false);

    let activities = result["activities"].as_array().unwrap();
    assert!(!activities.is_empty());

    let first_activity = &activities[0];
    assert_eq!(first_activity["id"], "row_1");
    assert_eq!(first_activity["height"], 5);
    assert_eq!(first_activity["kind"], "acp_task");
    assert_eq!(first_activity["escrow_txid"], "escrow");
    assert!(first_activity["details"].is_object());
    assert!(
        first_activity.get("timestamp").is_none(),
        "index rows carry chain heights, never wall-clock timestamps"
    );
}

#[tokio::test]
async fn activity_without_indexer_fails_closed() {
    assert!(UnavailableIndex
        .activities(&ActivityQuery::default())
        .is_err());
    let server = AgentApiServer::new(ServerConfig::default()).await.unwrap();
    let state = server.state().clone();
    let session = state
        .session_manager
        .create_session(
            AgentId([0u8; 33]),
            vec![strangecoin_api::session::SessionPermission::ReadActivity],
            strangecoin_api::session::SessionMetadata::default(),
        )
        .await
        .unwrap();
    assert!(state
        .methods
        .execute_method("agent_getActivity", &session, None)
        .await
        .is_err());
}

#[tokio::test]
async fn test_rate_limiting() {
    // Rate limiting is enforced in the HTTP handler layer (handle_json_rpc)
    // via RateLimiter, NOT inside MethodRegistry::execute_method — so test
    // the limiter directly: first 3 requests pass, next 2 are rejected.
    let limiter = strangecoin_api::server::RateLimiter::new(3);
    let session_id = "agent_rate_limit_test";

    let mut allowed = 0;
    let mut denied = 0;

    for _ in 0..5 {
        if limiter.check_rate_limit(session_id).await {
            allowed += 1;
        } else {
            denied += 1;
        }
    }

    // Should have 3 successes and 2 rejections due to rate limiting
    assert_eq!(allowed, 3);
    assert_eq!(denied, 2);
}

#[tokio::test]
async fn test_session_expiration() {
    let config = ServerConfig {
        session_timeout: 1, // 1 second timeout
        ..Default::default()
    };

    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![strangecoin_api::session::SessionPermission::ReadAccount];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // Wait for session to expire
    sleep(Duration::from_secs(2)).await;

    // Expiry is enforced by the store on lookup: execute_method receives an
    // already-fetched session snapshot and does NOT re-check expiry, so the
    // correct place to observe expiration is session_manager.get_session.
    let result = state.session_manager.get_session(&session.session_id).await;

    assert!(result.is_err());
    if let Err(e) = result {
        assert!(
            e.to_string().starts_with("Session expired: agent_"),
            "unexpected error: {e}"
        );
    }
}

#[tokio::test]
async fn test_session_cleanup() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    let permissions = vec![strangecoin_api::session::SessionPermission::ReadAccount];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create multiple sessions
    let session1 = state
        .session_manager
        .create_session(agent_id.clone(), permissions.clone(), metadata.clone())
        .await
        .unwrap();

    let _session2 = state
        .session_manager
        .create_session(agent_id.clone(), permissions.clone(), metadata.clone())
        .await
        .unwrap();

    let _session3 = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // Verify all sessions exist
    assert_eq!(
        state
            .session_manager
            .list_sessions_for_agent(&session1.agent_id)
            .await
            .unwrap()
            .len(),
        3
    );

    // Close all sessions for the agent
    let closed_count = state
        .session_manager
        .close_agent_sessions(&session1.agent_id)
        .await
        .unwrap();

    assert_eq!(closed_count, 3);

    // Verify all sessions are closed
    assert_eq!(
        state
            .session_manager
            .list_sessions_for_agent(&session1.agent_id)
            .await
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
async fn test_error_handling() {
    let config = ServerConfig::default();
    let server = AgentApiServer::new(config).await.unwrap();
    let state = server.state().clone();

    let agent_id = AgentId([0u8; 33]);
    // SubmitTransaction is required for agent_signAndSubmitBatch — without it
    // the permission check fires before parameter validation and the
    // "Invalid parameters" assertion below would never see the real error.
    let permissions = vec![
        strangecoin_api::session::SessionPermission::ReadAccount,
        strangecoin_api::session::SessionPermission::SubmitTransaction,
    ];

    let metadata = strangecoin_api::session::SessionMetadata::default();

    // Create a session
    let session = state
        .session_manager
        .create_session(agent_id, permissions, metadata)
        .await
        .unwrap();

    // Test non-existent method
    let result = state
        .methods
        .execute_method("agent_nonExistentMethod", &session, Some(json!({})))
        .await;

    assert!(result.is_err());
    if let Err(e) = result {
        assert_eq!(e.to_string(), "Method not found: agent_nonExistentMethod");
    }

    // Test invalid parameters
    let result = state
        .methods
        .execute_method(
            "agent_signAndSubmitBatch",
            &session,
            Some(json!({
                "invalid_field": "invalid_value"
            })),
        )
        .await;

    assert!(result.is_err());
    if let Err(e) = result {
        assert!(e.to_string().contains("Invalid parameters"));
    }
}

#[tokio::test]
async fn activity_pagination_reports_real_totals_and_has_more() {
    let server = AgentApiServer::new_with_activity(ServerConfig::default(), Arc::new(BulkIndex))
        .await
        .unwrap();
    let state = server.state().clone();
    let session = state
        .session_manager
        .create_session(
            AgentId([0u8; 33]),
            vec![strangecoin_api::session::SessionPermission::ReadActivity],
            strangecoin_api::session::SessionMetadata::default(),
        )
        .await
        .unwrap();

    let first = state
        .methods
        .execute_method("agent_getActivity", &session, Some(json!({ "limit": 3 })))
        .await
        .unwrap();
    assert_eq!(first["activities"].as_array().unwrap().len(), 3);
    assert_eq!(first["total_count"], 7);
    assert_eq!(first["has_more"], true);

    let all = state
        .methods
        .execute_method("agent_getActivity", &session, Some(json!({ "limit": 10 })))
        .await
        .unwrap();
    assert_eq!(all["activities"].as_array().unwrap().len(), 7);
    assert_eq!(all["total_count"], 7);
    assert_eq!(all["has_more"], false);
}

#[tokio::test]
async fn pending_balance_without_mempool_is_explicitly_unsupported() {
    let backend: Arc<dyn strangecoin_api::AgentBackend> =
        Arc::new(strangecoin_api::MockBackend::new(3));
    let context = strangecoin_api::ApiContext::for_tests(backend);
    let session = context
        .session_manager
        .create_session(
            AgentId([0u8; 33]),
            vec![strangecoin_api::session::SessionPermission::ReadAccount],
            strangecoin_api::session::SessionMetadata::default(),
        )
        .await
        .unwrap();
    let mut methods = strangecoin_api::methods::MethodRegistry::new();
    methods.register_all_live(&context);

    let result = methods
        .execute_method(
            "agent_getBalance",
            &session,
            Some(json!({ "address": "rsc1test" })),
        )
        .await
        .unwrap();
    assert!(result["pending"].is_null());
    assert_eq!(result["pending_available"], false);
    assert_eq!(result["pending_note"], "unsupported_until_stage_5");
}
