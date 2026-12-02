//! Read-only explorer REST API (S4-core-P05).
//!
//! The web-facing surface of `crates/strangecoin-api`: deterministic JSON
//! views over the same [`ChainBackend`] used by `eth_*`/`sc_*`. There are no
//! write endpoints and no consensus decisions here — every response is a pure
//! function of chain state (invariant #23).
//!
//! S4-core-P07 (indexer) is not closed yet, so address search and event
//! filters are bounded/tip-only degradations of the full design; the gaps are
//! marked explicitly in every response and in `docs/spec/explorer_api.md`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use tower_http::cors::CorsLayer;
use tracing::info;

use crate::backend::ChainBackend;
use crate::rate_limit::{TokenBucketConfig, TokenBucketRateLimiter};

mod handlers;
mod types;

pub use types::*;

/// Versioned prefix shared with the OpenAPI document and the SPA (S4-ui-P01).
pub const API_PREFIX: &str = "/api/v1";
/// Default page size when the client omits `limit`.
pub const DEFAULT_LIMIT: usize = 20;
/// Hard cap on `limit`, independent of the per-node configuration.
pub const HARD_MAX_LIMIT: usize = 100;
/// Bounded height window for address scans without S4-core-P07.
pub const DEFAULT_SCAN_BLOCKS: u64 = 1_000;

/// Route inventory — the single source of truth checked against
/// `docs/spec/explorer_api.yaml` by `tests/explorer_openapi_sync.rs`.
pub const ROUTES: &[(&str, &str)] = &[
    ("/api/v1/blocks", "GET"),
    ("/api/v1/blocks/{height_or_hash}/txs", "GET"),
    ("/api/v1/txs/{txid}", "GET"),
    ("/api/v1/addresses/{address}", "GET"),
    ("/api/v1/contracts/{address}", "GET"),
    ("/api/v1/events", "GET"),
    ("/api/v1/search", "GET"),
    ("/health", "GET"),
];

/// Transport-level configuration for the explorer listener.
#[derive(Debug, Clone)]
pub struct ExplorerConfig {
    /// Loopback bind address (the operator supplies a reverse proxy for TLS).
    pub listen_addr: SocketAddr,
    /// Sustained request budget per client IP (requests/minute).
    pub requests_per_minute: u32,
    /// Per-page item cap configured by the operator (clamped to `HARD_MAX_LIMIT`).
    pub max_limit: usize,
    /// Maximum height window scanned by address search / address views.
    pub scan_blocks: u64,
    /// Explicit CORS allowlist; empty means no CORS headers at all.
    pub allowed_origins: Vec<String>,
    /// Cache lifetime (seconds) for content-addressed responses.
    pub cache_max_age_secs: u64,
}

impl Default for ExplorerConfig {
    fn default() -> Self {
        ExplorerConfig {
            listen_addr: "127.0.0.1:8547".parse().expect("literal loopback address"),
            requests_per_minute: 600,
            max_limit: DEFAULT_LIMIT,
            scan_blocks: DEFAULT_SCAN_BLOCKS,
            allowed_origins: Vec::new(),
            cache_max_age_secs: 3_600,
        }
    }
}

impl ExplorerConfig {
    /// Fail-closed sanity check at config load / server construction.
    pub fn validate(&self) -> Result<(), String> {
        if self.requests_per_minute == 0 {
            return Err("explorer.requests_per_minute must be non-zero".into());
        }
        if self.max_limit == 0 || self.max_limit > HARD_MAX_LIMIT {
            return Err(format!(
                "explorer.max_limit must be in 1..={HARD_MAX_LIMIT}"
            ));
        }
        if self.scan_blocks == 0 {
            return Err("explorer.scan_blocks must be non-zero".into());
        }
        Ok(())
    }
}

/// Shared state of the explorer router.
#[derive(Clone)]
pub struct ExplorerState {
    /// Node data plane (read bridge only).
    pub backend: Arc<dyn ChainBackend>,
    /// Deterministic per-IP token buckets.
    pub limiter: Arc<Mutex<TokenBucketRateLimiter>>,
    /// Transport limits.
    pub config: Arc<ExplorerConfig>,
    /// Injected clock edge — wall clock in production, a fixed value in tests.
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl ExplorerState {
    /// Production state: wall clock is read once per request, only at the
    /// rate-limit edge (never in a response body).
    pub fn new(config: ExplorerConfig, backend: Arc<dyn ChainBackend>) -> Self {
        Self::with_clock(config, backend, || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0)
        })
    }

    /// Test state: a pure clock makes every verdict reproducible.
    pub fn with_clock<F>(config: ExplorerConfig, backend: Arc<dyn ChainBackend>, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        let rpm = config.requests_per_minute.max(1);
        let bucket_config = TokenBucketConfig {
            capacity: (rpm / 6).max(1),
            refill_per_sec: (rpm / 60).max(1),
            max_keys: 10_000,
        };
        ExplorerState {
            backend,
            limiter: Arc::new(Mutex::new(TokenBucketRateLimiter::new(bucket_config))),
            config: Arc::new(config),
            now_ms: Arc::new(clock),
        }
    }

    /// Consume one token for `key`. A poisoned lock fails closed.
    pub fn consume(&self, key: &str) -> bool {
        match self.limiter.lock() {
            Ok(mut limiter) => limiter.try_consume_at(key, (self.now_ms)()),
            Err(_) => false,
        }
    }
}

/// Typed error shared by every handler and middleware.
#[derive(Debug)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Stable machine-readable code.
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
}

impl ApiError {
    pub fn bad_request(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::BAD_REQUEST,
            code: "invalid_params",
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: message.into(),
        }
    }

    pub fn rate_limited() -> Self {
        ApiError {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "rate_limited",
            message: "request budget exhausted".into(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(serde_json::json!({
                "error": { "code": self.code, "message": self.message }
            })),
        )
            .into_response()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Read-only explorer server. Kept separate from `JsonRpcServer` so an
/// operator can enable the web surface independently of the JSON-RPC port.
pub struct ExplorerServer {
    state: ExplorerState,
}

impl ExplorerServer {
    pub fn new(config: ExplorerConfig, backend: Arc<dyn ChainBackend>) -> Self {
        ExplorerServer {
            state: ExplorerState::new(config, backend),
        }
    }

    pub fn state(&self) -> &ExplorerState {
        &self.state
    }

    /// Router usable with `tower::ServiceExt::oneshot` in-process.
    pub fn router(&self) -> Router {
        explorer_router(self.state.clone())
    }

    /// Serve until the node's shutdown flag is set.
    pub async fn serve(self, shutdown: Arc<AtomicBool>) -> Result<(), String> {
        let addr = self.state.config.listen_addr;
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|err| format!("cannot bind explorer HTTP {addr}: {err}"))?;
        info!(target: "explorer", http = %addr, "explorer REST listener enabled");
        axum::serve(
            listener,
            self.router()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(wait_shutdown(shutdown))
        .await
        .map_err(|err| format!("explorer HTTP server error: {err}"))
    }
}

async fn wait_shutdown(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Build the GET-only router with rate limit, cache headers and CORS.
pub fn explorer_router(state: ExplorerState) -> Router {
    Router::new()
        .route("/api/v1/blocks", get(handlers::blocks))
        .route(
            "/api/v1/blocks/{height_or_hash}/txs",
            get(handlers::block_transactions),
        )
        .route("/api/v1/txs/{txid}", get(handlers::transaction))
        .route("/api/v1/addresses/{address}", get(handlers::address))
        .route("/api/v1/contracts/{address}", get(handlers::contract))
        .route("/api/v1/events", get(handlers::events))
        .route("/api/v1/search", get(handlers::search))
        .route("/health", get(handlers::health))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit_middleware,
        ))
        .layer(middleware::from_fn_with_state(state.clone(), cache_headers))
        .layer(cors_layer(&state.config))
        .with_state(state)
}

async fn rate_limit_middleware(
    State(state): State<ExplorerState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    if !state.consume(&peer.ip().to_string()) {
        return ApiError::rate_limited().into_response();
    }
    next.run(request).await
}

/// Content-addressed paths can be cached by height/txid; tip-derived paths
/// must not be. Only the header varies — JSON bodies stay pure chain data.
async fn cache_headers(
    State(state): State<ExplorerState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let immutable = path.starts_with("/api/v1/txs/")
        || (path.starts_with("/api/v1/blocks/") && path.ends_with("/txs"));
    let mut response = next.run(request).await;
    let value = if immutable {
        format!("public, max-age={}", state.config.cache_max_age_secs)
    } else {
        "no-store".to_string()
    };
    if let Ok(value) = HeaderValue::from_str(&value) {
        response.headers_mut().insert(header::CACHE_CONTROL, value);
    }
    response
}

fn cors_layer(config: &ExplorerConfig) -> CorsLayer {
    let origins = config
        .allowed_origins
        .iter()
        .filter_map(|origin| HeaderValue::from_str(origin).ok())
        .collect::<Vec<_>>();
    if origins.is_empty() {
        CorsLayer::new()
    } else {
        CorsLayer::new()
            .allow_origin(origins)
            .allow_methods([Method::GET])
    }
}
