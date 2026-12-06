//! JSON-RPC server for agent operations

use axum::{
    extract::State,
    response::Json,
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tower_http::cors::CorsLayer;
use tracing::{error, info, warn};

use crate::context::ApiContext;
use crate::methods::MethodRegistry;
use crate::{
    auth::AuthMiddleware,
    auth::SessionToken,
    error::{AgentError, AgentResult},
    session::{AgentSession, SessionMetadata},
    AgentSessionManager,
};
use strangecoin_core::types::AgentId;

/// Server configuration
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Listen address
    pub listen_addr: SocketAddr,
    /// Session timeout in seconds
    pub session_timeout: u64,
    /// Maximum sessions per agent
    pub max_sessions_per_agent: usize,
    /// Enable CORS
    pub enable_cors: bool,
    /// Enable rate limiting
    pub enable_rate_limit: bool,
    /// Rate limit requests per minute per session
    pub rate_limit_per_minute: usize,
    /// Challenge TTL in seconds for the session-open flow (spec §5.1) —
    /// single-use, unauthenticated `agent_getChallenge` challenges expire
    /// after this many seconds.
    pub challenge_ttl_sec: u64,
    /// Server seed for session-scoped batch subkey derivation (spec §5.2).
    /// `None` → a random seed is generated once at server construction
    /// (session subkeys are in-memory anyway — they die with the server).
    pub subkey_seed: Option<[u8; 32]>,
    /// Deployed `BatchExecutor` address — `agent_signAndSubmitBatch`
    /// target; empty string = batch submit returns a clear error.
    pub batch_executor: String,
    /// EscrowVault address for `agent_estimateTaskCost` simulations;
    /// empty string = acp_task estimates return a clear error.
    pub escrow_vault: String,
    /// Gas budget for the outer batch `Call` tx (the block gas limit is
    /// 1M — keep well under it so a batch never blocks block assembly).
    pub batch_gas_limit: u64,
    /// How many block heights `agent_getActivity` scans back (bounded
    /// chain scan — the Stage 4 indexer S4-core-P07 replaces it later).
    pub activity_scan_blocks: u64,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            listen_addr: "127.0.0.1:9002".parse().unwrap(),
            session_timeout: 3600, // 1 hour
            max_sessions_per_agent: 10,
            enable_cors: true,
            enable_rate_limit: true,
            rate_limit_per_minute: 60,
            challenge_ttl_sec: 300,
            subkey_seed: None,
            batch_executor: String::new(),
            escrow_vault: String::new(),
            batch_gas_limit: 200_000,
            activity_scan_blocks: 1_000,
        }
    }
}

impl ServerConfig {
    /// Deterministic config for tests: fixed subkey seed so session
    /// subkeys (and their addresses) are reproducible across runs.
    pub fn test_default() -> Self {
        ServerConfig {
            subkey_seed: Some([0x5A; 32]),
            ..ServerConfig::default()
        }
    }

    /// The seed subkeys are derived from — a server-generated random one
    /// when `subkey_seed` is `None` (generated once, kept for the
    /// server's lifetime; sessions are in-memory so nothing outlives it).
    pub fn effective_subkey_seed(&self) -> [u8; 32] {
        self.subkey_seed.unwrap_or_else(|| {
            use std::sync::OnceLock;
            static SEED: OnceLock<[u8; 32]> = OnceLock::new();
            *SEED.get_or_init(|| {
                let a = uuid::Uuid::new_v4();
                let b = uuid::Uuid::new_v4();
                let mut seed = [0u8; 32];
                seed[..16].copy_from_slice(a.as_bytes());
                seed[16..].copy_from_slice(b.as_bytes());
                seed
            })
        })
    }
}

/// JSON-RPC request
#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    /// JSON-RPC version
    pub jsonrpc: String,
    /// Request ID
    pub id: serde_json::Value,
    /// Method name
    pub method: String,
    /// Method parameters
    pub params: Option<serde_json::Value>,
}

/// JSON-RPC response
#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    /// JSON-RPC version
    pub jsonrpc: String,
    /// Response ID
    pub id: serde_json::Value,
    /// Result or error (JSON-RPC 2.0: exactly one field is present).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

/// JSON-RPC error
#[derive(Debug, Serialize)]
pub struct JsonRpcError {
    /// Error code
    pub code: i32,
    /// Error message
    pub message: String,
    /// Error data (optional)
    pub data: Option<serde_json::Value>,
}

impl JsonRpcResponse {
    /// Create a successful response
    pub fn success(id: serde_json::Value, result: serde_json::Value) -> Self {
        JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    /// Create an error response
    pub fn error(id: serde_json::Value, code: i32, message: String) -> Self {
        JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message,
                data: None,
            }),
        }
    }
}

/// Server state
#[derive(Clone)]
pub struct ServerState {
    /// Session manager
    pub session_manager: Arc<AgentSessionManager>,
    /// Authentication middleware
    pub auth: Arc<AuthMiddleware>,
    /// Method registry
    pub methods: Arc<MethodRegistry>,
    /// Rate limiter (could be implemented using Redis or in-memory)
    pub rate_limiter: Option<Arc<RateLimiter>>,
    /// Server configuration
    pub config: Arc<ServerConfig>,
    /// Live node context (`None` for offline/test servers).
    pub context: Option<Arc<ApiContext>>,
}

/// Simple rate limiter for demonstration
#[derive(Clone)]
pub struct RateLimiter {
    requests: Arc<tokio::sync::RwLock<HashMap<String, Vec<u64>>>>,
    max_requests_per_minute: usize,
}

impl RateLimiter {
    pub fn new(max_requests_per_minute: usize) -> Self {
        RateLimiter {
            requests: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            max_requests_per_minute,
        }
    }

    pub async fn check_rate_limit(&self, session_id: &str) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let mut requests = self.requests.write().await;
        let session_requests = requests
            .entry(session_id.to_string())
            .or_insert_with(Vec::new);

        // Remove old requests (older than 1 minute)
        session_requests.retain(|&timestamp| now - timestamp < 60);

        // Check if we can add a new request
        if session_requests.len() < self.max_requests_per_minute {
            session_requests.push(now);
            true
        } else {
            false
        }
    }
}

/// Agent API server
pub struct AgentApiServer {
    config: ServerConfig,
    state: ServerState,
}

impl AgentApiServer {
    /// Create a new agent API server without an indexer source.
    /// `agent_getActivity` then returns a typed "indexer unavailable" error.
    pub async fn new(config: ServerConfig) -> AgentResult<Self> {
        Self::new_with_activity(config, Arc::new(crate::activity::UnavailableIndex)).await
    }

    /// Live node server (AI-P06): all 15 methods read from `context`;
    /// `agent_getActivity` uses the injected `ActivityIndex`.
    pub async fn new_live(config: ServerConfig, context: Arc<ApiContext>) -> AgentResult<Self> {
        let mut methods = MethodRegistry::new();
        methods.register_all_live(&context);
        let state = ServerState {
            session_manager: context.session_manager.clone(),
            auth: context.auth.clone(),
            methods: Arc::new(methods),
            rate_limiter: if config.enable_rate_limit {
                Some(Arc::new(RateLimiter::new(config.rate_limit_per_minute)))
            } else {
                None
            },
            config: Arc::new(config.clone()),
            context: Some(context),
        };
        Ok(AgentApiServer { config, state })
    }

    /// Create a new agent API server backed by a live activity index
    /// (S4-core-P07). Offline/test constructor — node wiring uses `new_live`.
    pub async fn new_with_activity(
        config: ServerConfig,
        activity: Arc<dyn crate::activity::ActivityIndex>,
    ) -> AgentResult<Self> {
        // Initialize session store
        let session_store = Arc::new(crate::session::InMemorySessionStore::new());

        // Initialize authentication
        let auth = Arc::new(AuthMiddleware::new());

        // Initialize session manager
        let session_manager = Arc::new(AgentSessionManager::new(
            session_store,
            auth.auth().clone(),
            Duration::from_secs(config.session_timeout),
            config.max_sessions_per_agent,
        ));

        // Initialize method registry
        let mut methods = MethodRegistry::new();
        methods
            .register_all_methods_with_activity(&session_manager, &auth, activity)
            .await?;
        let methods = Arc::new(methods);

        // Initialize rate limiter
        let rate_limiter = if config.enable_rate_limit {
            Some(Arc::new(RateLimiter::new(config.rate_limit_per_minute)))
        } else {
            None
        };

        let state = ServerState {
            session_manager,
            auth,
            methods,
            rate_limiter,
            config: Arc::new(config.clone()),
            context: None,
        };

        Ok(AgentApiServer { config, state })
    }

    /// Start the server, stopping when the node's shutdown flag is set.
    pub async fn serve_with_shutdown(
        self,
        flag: Arc<std::sync::atomic::AtomicBool>,
    ) -> AgentResult<()> {
        use std::sync::atomic::Ordering;
        let app = Router::new()
            .route("/rpc", post(handle_json_rpc))
            .route("/health", get(handle_health))
            .with_state(self.state.clone())
            .layer(if self.config.enable_cors {
                CorsLayer::permissive()
            } else {
                CorsLayer::new()
            });
        let listener = TcpListener::bind(self.config.listen_addr)
            .await
            .map_err(|e| {
                AgentError::InternalError(format!("bind {}: {e}", self.config.listen_addr))
            })?;
        info!("Agent API server listening on {}", self.config.listen_addr);
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                while !flag.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await
            .map_err(|e| AgentError::InternalError(format!("server error: {e}")))
    }

    /// Start the server (no shutdown flag — offline/test use).
    pub async fn serve(self) -> AgentResult<()> {
        let app = Router::new()
            .route("/rpc", post(handle_json_rpc))
            .route("/health", get(handle_health))
            .with_state(self.state.clone())
            .layer(if self.config.enable_cors {
                CorsLayer::permissive()
            } else {
                tower_http::cors::CorsLayer::new()
            });

        let listener = TcpListener::bind(self.config.listen_addr)
            .await
            .map_err(|e| {
                crate::error::AgentError::InternalError(format!(
                    "Failed to bind to {}: {}",
                    self.config.listen_addr, e
                ))
            })?;

        info!("Agent API server listening on {}", self.config.listen_addr);

        axum::serve(listener, app)
            .await
            .map_err(|e| crate::error::AgentError::InternalError(format!("Server error: {}", e)))?;

        Ok(())
    }

    /// Get server state for testing
    pub fn state(&self) -> &ServerState {
        &self.state
    }
}

/// Extract a bearer token. Live mode skips the legacy wall-clock token
/// expiry check — session TTL is height-based and enforced by the store.
fn bearer_token(
    auth: &AuthMiddleware,
    headers: &axum::http::HeaderMap,
    live: bool,
) -> std::result::Result<SessionToken, AgentError> {
    if !live {
        return auth.extract_session_token(headers);
    }
    let header = headers
        .get("Authorization")
        .ok_or_else(|| AgentError::AuthenticationFailed("Missing Authorization header".into()))?;
    let value = header
        .to_str()
        .map_err(|_| AgentError::AuthenticationFailed("Invalid Authorization header".into()))?;
    let raw = value
        .strip_prefix("Bearer ")
        .ok_or_else(|| AgentError::AuthenticationFailed("Invalid token format".into()))?;
    let token: SessionToken = serde_json::from_str(raw)
        .map_err(|_| AgentError::AuthenticationFailed("Invalid token format".into()))?;
    if !token.verify_signature() {
        return Err(AgentError::InvalidSessionToken);
    }
    Ok(token)
}

/// Handle JSON-RPC requests
pub async fn handle_json_rpc(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<JsonRpcRequest>,
) -> Json<JsonRpcResponse> {
    info!("JSON-RPC request: {} {:?}", request.method, request.params);

    let live = state.context.is_some();
    // The first step of `agent_getSession` (challenge issuance) is
    // unauthenticated by design — the caller proves key ownership in step 2.
    let challenge_step = live && request.method == "agent_getSession";
    let session_id = if challenge_step {
        "challenge-bootstrap".to_owned()
    } else {
        let token = match bearer_token(&state.auth, &headers, live) {
            Ok(token) => token,
            Err(e) => {
                warn!("Authentication failed: {}", e);
                return Json(JsonRpcResponse::error(
                    request.id,
                    e.json_rpc_code(),
                    e.to_string(),
                ));
            }
        };
        token.session_id
    };

    // Check rate limit (per session for authenticated calls, per pseudo-key
    // for unauthenticated challenge issuance).
    if state.config.enable_rate_limit {
        if let Some(limiter) = &state.rate_limiter {
            if !limiter.check_rate_limit(&session_id).await {
                return Json(JsonRpcResponse::error(
                    request.id,
                    AgentError::RateLimitExceeded.json_rpc_code(),
                    "Rate limit exceeded".to_string(),
                ));
            }
        }
    }

    let actual_session = if challenge_step {
        AgentSession::new_at_height(
            session_id,
            AgentId([0u8; 33]),
            Vec::new(),
            0,
            0,
            SessionMetadata::default(),
        )
    } else {
        match state.session_manager.get_session(&session_id).await {
            Ok(session) => session,
            Err(e) => {
                return Json(JsonRpcResponse::error(
                    request.id,
                    AgentError::SessionNotFound("Session not found".to_string()).json_rpc_code(),
                    format!("Session not found: {e}"),
                ));
            }
        }
    };

    // Find and execute the method
    match state
        .methods
        .execute_method(&request.method, &actual_session, request.params)
        .await
    {
        Ok(result) => Json(JsonRpcResponse::success(request.id, result)),
        Err(e) => {
            error!("Method execution failed: {}", e);
            Json(JsonRpcResponse::error(
                request.id,
                e.json_rpc_code(),
                e.to_string(),
            ))
        }
    }
}

/// Handle health check requests
async fn handle_health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "healthy",
        "timestamp": chrono::Utc::now(),
        "version": env!("CARGO_PKG_VERSION")
    }))
}

/// Batch JSON-RPC request
#[derive(Debug, Deserialize)]
pub struct BatchJsonRpcRequest {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    pub method: String,
    pub params: Option<serde_json::Value>,
}

/// Batch JSON-RPC response
#[derive(Debug, Serialize)]
pub struct BatchJsonRpcResponse {
    pub jsonrpc: String,
    pub id: serde_json::Value,
    pub result: Option<serde_json::Value>,
    pub error: Option<JsonRpcError>,
}

/// Handle batch JSON-RPC requests
pub async fn handle_batch_json_rpc(
    State(state): State<ServerState>,
    headers: axum::http::HeaderMap,
    Json(requests): Json<Vec<BatchJsonRpcRequest>>,
) -> Json<Vec<BatchJsonRpcResponse>> {
    let mut responses = Vec::new();

    // Extract session token once for all requests in the batch
    let session = match state.auth.extract_session_token(&headers) {
        Ok(session) => session,
        Err(e) => {
            // Return error for all requests in the batch
            for request in requests {
                responses.push(BatchJsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: request.id,
                    result: None,
                    error: Some(JsonRpcError {
                        code: e.json_rpc_code(),
                        message: e.to_string(),
                        data: None,
                    }),
                });
            }
            return Json(responses);
        }
    };

    // Process each request in the batch
    for request in requests {
        info!(
            "Batch JSON-RPC request: {} {:?}",
            request.method, request.params
        );

        // Check rate limit for each request
        if state.config.enable_rate_limit {
            if let Some(limiter) = &state.rate_limiter {
                if !limiter.check_rate_limit(&session.session_id).await {
                    responses.push(BatchJsonRpcResponse {
                        jsonrpc: "2.0".to_string(),
                        id: request.id,
                        result: None,
                        error: Some(JsonRpcError {
                            code: crate::error::AgentError::RateLimitExceeded.json_rpc_code(),
                            message: "Rate limit exceeded".to_string(),
                            data: None,
                        }),
                    });
                    continue;
                }
            }
        }

        // Execute method
        // Get the actual session from the session manager
        let actual_session = match state.session_manager.get_session(&session.session_id).await {
            Ok(session) => session,
            Err(e) => {
                responses.push(BatchJsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: request.id,
                    result: None,
                    error: Some(JsonRpcError {
                        code: e.json_rpc_code(),
                        message: format!("Session not found: {}", e),
                        data: None,
                    }),
                });
                continue;
            }
        };

        match state
            .methods
            .execute_method(&request.method, &actual_session, request.params)
            .await
        {
            Ok(result) => {
                responses.push(BatchJsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: request.id,
                    result: Some(result),
                    error: None,
                });
            }
            Err(e) => {
                error!("Batch method execution failed: {}", e);
                responses.push(BatchJsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: request.id,
                    result: None,
                    error: Some(JsonRpcError {
                        code: e.json_rpc_code(),
                        message: e.to_string(),
                        data: None,
                    }),
                });
            }
        }
    }

    Json(responses)
}

// ─────────────────────────── S4-core-P01 ───────────────────────────
// JSON-RPC 2.0 HTTP + WS surface for `eth_*`/`sc_*`. Kept separate from
// `AgentApiServer` above: the agent_* live wiring is AI-P06 and must not
// inherit any hardcoded method data from the old registry.

use axum::http::HeaderMap;
use axum::{body::Bytes, extract::ConnectInfo};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, Semaphore};

use crate::acp_relay::{AcpRelay, AcpRelayError, AcpSessionGate, MAX_ACP_RELAY_BYTES};
use crate::backend::ChainBackend;
use crate::error::{RpcError, RpcResult};
use crate::rate_limit::{TokenBucketConfig, TokenBucketRateLimiter};
use crate::session::SessionPermission;

/// Configuration for the public JSON-RPC surface.
#[derive(Debug, Clone)]
pub struct RpcServerConfig {
    /// HTTP POST endpoint address (default 8545).
    pub http_addr: SocketAddr,
    /// WebSocket subscription endpoint address (default 8546).
    pub ws_addr: SocketAddr,
    /// Concurrent connections across both transports (0 = unlimited).
    pub max_connections: usize,
    /// Sustained request budget per client IP, in requests/minute.
    pub requests_per_minute: u32,
    /// Per-request timeout; rejection is a typed `-32603` error.
    pub request_timeout_ms: u64,
    /// Maximum JSON-RPC batch length (bounded memory).
    pub max_batch_size: usize,
}

impl Default for RpcServerConfig {
    fn default() -> Self {
        RpcServerConfig {
            http_addr: "127.0.0.1:8545".parse().unwrap(),
            ws_addr: "127.0.0.1:8546".parse().unwrap(),
            max_connections: 100,
            requests_per_minute: 600,
            request_timeout_ms: 5_000,
            max_batch_size: 64,
        }
    }
}

pub trait RequestMetrics: Send + Sync {
    fn record(&self, ok: bool, elapsed: Duration);
}

/// Shared state of the `eth_*`/`sc_*` server.
#[derive(Clone)]
pub struct RpcState {
    /// Node data plane (read bridge + signed-tx relay).
    pub backend: Arc<dyn ChainBackend>,
    /// Per-client token buckets (deterministic algorithm, injected clock edge).
    pub limiter: Arc<Mutex<TokenBucketRateLimiter>>,
    /// Connection budget shared by HTTP and WS.
    pub connections: Arc<Semaphore>,
    /// Server limits.
    pub config: Arc<RpcServerConfig>,
    pub metrics: Option<Arc<dyn RequestMetrics>>,
    pub acp_relay: Option<Arc<dyn AcpRelay>>,
    pub acp_session_gate: Option<Arc<dyn AcpSessionGate>>,
}

impl RpcState {
    /// Fail-closed rate-limit check for the WS handshake path, where the
    /// handler is synchronous (no `.await` available while parsing a frame).
    pub fn consume_ws(&self, key: &str) -> bool {
        match self.limiter.try_lock() {
            Ok(mut limiter) => limiter.try_consume(key),
            Err(_) => false,
        }
    }

    /// Build state from config and backend.
    pub fn new(config: RpcServerConfig, backend: Arc<dyn ChainBackend>) -> Self {
        let rpm = config.requests_per_minute.max(1);
        let bucket_config = TokenBucketConfig {
            // Burst = 10 seconds of sustained traffic; never zero.
            capacity: (rpm / 6).max(1),
            refill_per_sec: (rpm / 60).max(1),
            max_keys: 10_000,
        };
        let permits = if config.max_connections == 0 {
            usize::MAX
        } else {
            config.max_connections
        };
        RpcState {
            backend,
            limiter: Arc::new(Mutex::new(TokenBucketRateLimiter::new(bucket_config))),
            connections: Arc::new(Semaphore::new(permits)),
            config: Arc::new(config),
            metrics: None,
            acp_relay: None,
            acp_session_gate: None,
        }
    }

    pub fn with_metrics(mut self, metrics: Arc<dyn RequestMetrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    pub fn with_acp_relay(
        mut self,
        relay: Arc<dyn AcpRelay>,
        gate: Arc<dyn AcpSessionGate>,
    ) -> Self {
        self.acp_relay = Some(relay);
        self.acp_session_gate = Some(gate);
        self
    }
}

/// JSON-RPC 2.0 server: HTTP POST (`/rpc`, `/`) and WS (`/ws`).
pub struct JsonRpcServer {
    state: RpcState,
}

impl JsonRpcServer {
    /// Create a server over the given chain backend.
    pub fn new(config: RpcServerConfig, backend: Arc<dyn ChainBackend>) -> Self {
        JsonRpcServer {
            state: RpcState::new(config, backend),
        }
    }

    /// Shared state (for in-process tests and wiring).
    pub fn state(&self) -> &RpcState {
        &self.state
    }

    pub fn with_metrics(mut self, metrics: Arc<dyn RequestMetrics>) -> Self {
        self.state = self.state.with_metrics(metrics);
        self
    }

    pub fn with_acp_relay(
        mut self,
        relay: Arc<dyn AcpRelay>,
        gate: Arc<dyn AcpSessionGate>,
    ) -> Self {
        self.state = self.state.with_acp_relay(relay, gate);
        self
    }

    /// HTTP router (usable with `tower::ServiceExt::oneshot`).
    pub fn http_router(&self) -> Router {
        Router::new()
            .route("/rpc", post(handle_rpc))
            .route("/", post(handle_rpc))
            .route("/health", get(handle_rpc_health))
            .with_state(self.state.clone())
    }

    /// WebSocket router.
    pub fn ws_router(&self) -> Router {
        Router::new()
            .route("/ws", get(crate::ws::ws_handler))
            .with_state(self.state.clone())
    }

    /// Serve both transports until the shared shutdown flag is set.
    pub async fn serve(self, shutdown: Arc<AtomicBool>) -> RpcResult<()> {
        let http_listener = TcpListener::bind(self.state.config.http_addr)
            .await
            .map_err(|e| {
                RpcError::Internal(format!(
                    "cannot bind HTTP {}: {e}",
                    self.state.config.http_addr
                ))
            })?;
        let ws_listener = TcpListener::bind(self.state.config.ws_addr)
            .await
            .map_err(|e| {
                RpcError::Internal(format!("cannot bind WS {}: {e}", self.state.config.ws_addr))
            })?;

        info!(
            target: "rpc",
            http = %self.state.config.http_addr,
            ws = %self.state.config.ws_addr,
            "JSON-RPC server listening"
        );

        let ws_shutdown = Arc::clone(&shutdown);
        let ws_router = self.ws_router();
        let ws_task = tokio::spawn(async move {
            if let Err(err) = axum::serve(
                ws_listener,
                ws_router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(wait_shutdown(ws_shutdown))
            .await
            {
                error!(target: "rpc", %err, "WebSocket server exited");
            }
        });

        let result = axum::serve(
            http_listener,
            self.http_router()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(wait_shutdown(shutdown))
        .await
        .map_err(|e| RpcError::Internal(format!("HTTP server error: {e}")));

        ws_task.abort();
        result
    }
}

/// Poll the node's shutdown flag — no cancellation token dependency needed.
async fn wait_shutdown(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Deterministic health response: no wall-clock field (invariant #23).
async fn handle_rpc_health(State(state): State<RpcState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "healthy",
        "version": env!("CARGO_PKG_VERSION"),
        "chainId": state.backend.chain_id(),
    }))
}

/// POST body: one JSON-RPC object or a bounded batch array.
pub async fn handle_rpc(
    State(state): State<RpcState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Json<serde_json::Value> {
    let parsed = serde_json::from_slice::<serde_json::Value>(&body);
    let value = match parsed {
        Ok(value) => value,
        Err(err) => {
            return Json(rpc_error(
                serde_json::Value::Null,
                RpcError::InvalidParams(format!("malformed JSON: {err}")),
            ))
        }
    };

    match value {
        serde_json::Value::Array(requests) => {
            if requests.len() > state.config.max_batch_size {
                return Json(rpc_error(
                    serde_json::Value::Null,
                    RpcError::InvalidParams(format!(
                        "batch exceeds {} entries",
                        state.config.max_batch_size
                    )),
                ));
            }
            let mut responses = Vec::with_capacity(requests.len());
            for request in requests {
                responses.push(execute_one(&state, request, &peer, &headers).await);
            }
            Json(serde_json::Value::Array(responses))
        }
        single => Json(execute_one(&state, single, &peer, &headers).await),
    }
}

/// Execute a single request with rate limiting, timeout and typed errors.
async fn execute_one(
    state: &RpcState,
    request: serde_json::Value,
    peer: &SocketAddr,
    headers: &HeaderMap,
) -> serde_json::Value {
    let object = match request.as_object() {
        Some(object) => object,
        None => {
            return rpc_error(
                serde_json::Value::Null,
                RpcError::InvalidParams("request must be an object".into()),
            )
        }
    };
    let id = object.get("id").cloned().unwrap_or(serde_json::Value::Null);
    if object.get("jsonrpc").and_then(serde_json::Value::as_str) != Some("2.0") {
        return rpc_error(
            id,
            RpcError::InvalidParams("jsonrpc must be \"2.0\"".into()),
        );
    }
    let method = match object.get("method").and_then(serde_json::Value::as_str) {
        Some(method) => method.to_string(),
        None => return rpc_error(id, RpcError::InvalidParams("missing method".into())),
    };
    let params = object.get("params").cloned();
    let started = std::time::Instant::now();

    let key = peer.ip().to_string();
    let allowed = state.limiter.lock().await.try_consume(&key);
    if !allowed {
        return rpc_error(id.clone(), RpcError::RateLimited);
    }

    let _permit = match state.connections.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => return rpc_error(id.clone(), RpcError::TooManyConnections),
    };

    let backend = Arc::clone(&state.backend);
    let auth_header = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let timeout = Duration::from_millis(state.config.request_timeout_ms);
    let outcome = tokio::time::timeout(timeout, async move {
        if method == "agent_acpSend" {
            acp_send_via_relay(state, auth_header.as_deref(), params.as_ref()).await
        } else if method.starts_with("eth_") {
            crate::eth::dispatch(&method, params.as_ref(), backend.as_ref())
        } else if method.starts_with("sc_") {
            crate::sc::dispatch(&method, params.as_ref(), backend.as_ref())
        } else {
            Err(RpcError::MethodNotFound(method))
        }
    })
    .await;

    let response = match outcome {
        Ok(Ok(result)) => serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        }),
        Ok(Err(err)) => rpc_error(id, err),
        Err(_) => rpc_error(
            id,
            RpcError::Internal(format!(
                "request timed out after {} ms",
                state.config.request_timeout_ms
            )),
        ),
    };
    if let Some(metrics) = &state.metrics {
        metrics.record(response.get("error").is_none(), started.elapsed());
    }
    response
}

fn relay_error(error: AcpRelayError) -> RpcError {
    match error {
        AcpRelayError::Unavailable(why) => RpcError::AcpRelayUnavailable(why),
        AcpRelayError::TooLarge(size) => RpcError::InvalidParams(format!(
            "ACP frame exceeds {MAX_ACP_RELAY_BYTES} bytes: {size}"
        )),
        AcpRelayError::Malformed(why) => RpcError::InvalidParams(why),
        AcpRelayError::Rejected(why) => RpcError::AcpRejected(why),
    }
}

fn gate_error(error: AgentError) -> RpcError {
    match error {
        AgentError::PermissionDenied(why) => RpcError::AgentPermissionDenied(why),
        AgentError::InvalidParameters(why) => RpcError::InvalidParams(why),
        other => RpcError::AgentSessionRequired(other.to_string()),
    }
}

async fn acp_send_via_relay(
    state: &RpcState,
    bearer: Option<&str>,
    params: Option<&serde_json::Value>,
) -> RpcResult<serde_json::Value> {
    let Some(relay) = state.acp_relay.as_ref() else {
        return Err(RpcError::AcpRelayUnavailable(
            "no local ACP handler configured".into(),
        ));
    };
    let Some(gate) = state.acp_session_gate.as_ref() else {
        return Err(RpcError::AcpRelayUnavailable(
            "no agent session gate configured".into(),
        ));
    };
    let raw = bearer
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| RpcError::AgentSessionRequired("missing Bearer session token".into()))?;
    let caller = gate.authorize(raw).await.map_err(gate_error)?;
    if !caller.permissions.iter().any(|permission| {
        permission.includes(&SessionPermission::SubmitTransaction)
            || permission.includes(&SessionPermission::ManageBatches)
    }) {
        return Err(RpcError::AgentPermissionDenied("agent_acpSend".into()));
    }
    let key = format!("acp:{}", caller.session_id);
    if !state.limiter.lock().await.try_consume(&key) {
        return Err(RpcError::RateLimited);
    }
    let frame = params
        .unwrap_or(&serde_json::Value::Null)
        .get("frame")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| RpcError::InvalidParams("agent_acpSend needs frame (hex)".into()))?;
    let bytes = hex::decode(frame)
        .map_err(|_| RpcError::InvalidParams("agent_acpSend frame is not hex".into()))?;
    if bytes.len() > MAX_ACP_RELAY_BYTES {
        return Err(RpcError::InvalidParams(format!(
            "ACP frame exceeds {MAX_ACP_RELAY_BYTES} bytes: {}",
            bytes.len()
        )));
    }
    let outcome = relay.relay(&bytes).map_err(relay_error)?;
    Ok(serde_json::json!({
        "status": "accepted",
        "kind": outcome.kind,
        "sender_agent_id": outcome.sender_agent_id,
        "escrow_txid": outcome.escrow_txid,
    }))
}

/// Build an error response with exactly one of `result`/`error` present.
pub fn rpc_error(id: serde_json::Value, error: RpcError) -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": error.code(),
            "message": error.to_string(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn test_json_rpc_request_parsing() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "agent_getSession",
            "params": {}
        });

        let rpc_request: JsonRpcRequest = serde_json::from_value(request).unwrap();
        assert_eq!(rpc_request.jsonrpc, "2.0");
        assert_eq!(rpc_request.id, serde_json::Value::Number(1.into()));
        assert_eq!(rpc_request.method, "agent_getSession");
        assert_eq!(rpc_request.params, Some(json!({})));
    }

    #[tokio::test]
    async fn test_json_rpc_response_creation() {
        let response = JsonRpcResponse::success(
            serde_json::Value::Number(1.into()),
            json!({"session_id": "test"}),
        );

        assert_eq!(response.jsonrpc, "2.0");
        assert_eq!(response.id, serde_json::Value::Number(1.into()));
        assert!(response.result.is_some());
        assert!(response.error.is_none());
    }

    #[tokio::test]
    async fn test_json_rpc_error_creation() {
        let response = JsonRpcResponse::error(
            serde_json::Value::Number(1.into()),
            -32001,
            "Session not found".to_string(),
        );

        assert_eq!(response.jsonrpc, "2.0");
        assert_eq!(response.id, serde_json::Value::Number(1.into()));
        assert!(response.result.is_none());
        assert!(response.error.is_some());
        assert_eq!(response.error.as_ref().unwrap().code, -32001);
        assert_eq!(
            response.error.as_ref().unwrap().message,
            "Session not found"
        );
    }

    #[tokio::test]
    async fn test_rate_limiter() {
        let limiter = RateLimiter::new(3);

        // Should allow first 3 requests
        assert!(limiter.check_rate_limit("test").await);
        assert!(limiter.check_rate_limit("test").await);
        assert!(limiter.check_rate_limit("test").await);

        // Should reject 4th request
        assert!(!limiter.check_rate_limit("test").await);
    }
}
