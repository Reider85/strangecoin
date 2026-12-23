//! S4-core-P06: faucet HTTP surface (`POST /fund`, `GET /status`).
//!
//! Determinism: every response is a pure function of the injected ledger,
//! injected UTC-day clock and persisted limiter state. Error codes are stable
//! strings for the S4-ui-P03 web form (`rate_limited`, `captcha_failed`,
//! `chain_mismatch`, `wallet_low`, `invalid_address`).

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strangecoin_core::address::decode_address;
use strangecoin_storage::StorageEngine;

use super::captcha::Captcha;
use super::client_ip::resolve as resolve_client_ip;
use super::config::FaucetConfig;
use super::error::FaucetError;
use super::hot_wallet::HotWallet;
use super::ledger::Ledger;
use super::rate_limit::{utc_day, FaucetLimiter, LimitVerdict};

#[derive(Debug, Serialize, Deserialize)]
pub struct FundRequest {
    pub address: String,
    #[serde(default)]
    pub captcha_token: Option<String>,
}

/// Raw inputs for client-IP resolution. The trust decision is made in the
/// handler where the faucet config is available (`client_ip::resolve`).
pub struct ClientIp {
    pub peer: Option<SocketAddr>,
    pub forwarded: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self {
            peer: parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0),
            forwarded: parts
                .headers
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        })
    }
}

pub struct FaucetState<E: StorageEngine> {
    pub config: FaucetConfig,
    pub ledger: Ledger,
    pub wallet: HotWallet,
    pub limiter: Arc<FaucetLimiter<E>>,
    pub captcha: Captcha,
    /// BF-S4-P04: optional in-process metrics handle. The health gauge changes
    /// only after a real `/status` or `/fund` check; without a handle it stays
    /// 0 (documented in the metric help text, never fabricated).
    #[cfg(feature = "metrics")]
    pub metrics: Option<Arc<crate::metrics::Metrics>>,
}

impl<E: StorageEngine> FaucetState<E> {
    pub fn new(
        config: FaucetConfig,
        ledger: Ledger,
        wallet: HotWallet,
        limiter: Arc<FaucetLimiter<E>>,
        captcha: Captcha,
    ) -> Self {
        Self {
            config,
            ledger,
            wallet,
            limiter,
            captcha,
            #[cfg(feature = "metrics")]
            metrics: None,
        }
    }

    #[cfg(feature = "metrics")]
    pub fn with_metrics(mut self, metrics: Arc<crate::metrics::Metrics>) -> Self {
        self.metrics = Some(metrics);
        self
    }

    pub async fn status(&self) -> Result<Value, FaucetError> {
        let node_chain = self.ledger.chain_id().await?;
        let address = self.wallet.address()?;
        let balance = self.ledger.balance(&address).await?;
        let gas_price = self.ledger.gas_price().await?;
        Ok(json!({
            "service": "strangecoin-faucet",
            "version": "1.0",
            "chain_id": self.config.chain_id,
            "node_chain_id": node_chain,
            "network": self.config.network_name(),
            "address": address,
            "balance": balance,
            "min_balance": self.wallet.min_balance(),
            "funds_available": balance >= self.wallet.min_balance(),
            "amount_per_request": self.wallet.amount(),
            "requests_per_ip_per_day": self.config.requests_per_ip_per_day,
            "requests_per_address_per_day": self.config.requests_per_address_per_day,
            "captcha_required": self.captcha.required(),
            "utc_day": utc_day(self.limiter.now()),
            "clock_scope": "ops-service-only",
            "fee_sponsorship": {
                "sponsored": true,
                "fees_paid_by": "faucet_hot_wallet",
                "available": gas_price.is_some(),
                "fee_market_active": gas_price.map(|price| price > 0),
                "gas_price_per_gas": gas_price
            }
        }))
    }

    pub async fn fund(&self, ip: &str, request: &FundRequest) -> Result<Value, FaucetError> {
        let node_chain = self.ledger.chain_id().await?;
        if node_chain != self.config.chain_id {
            return Err(FaucetError::ChainMismatch {
                expected: self.config.chain_id,
                actual: node_chain,
            });
        }
        let (_, address_chain) = decode_address(&request.address)?;
        if address_chain != self.config.chain_id {
            return Err(FaucetError::InvalidAddress(format!(
                "recipient chain {address_chain} != faucet chain {}",
                self.config.chain_id
            )));
        }
        self.captcha
            .verify(request.captcha_token.as_deref().unwrap_or(""))
            .await?;
        match self.limiter.try_consume(ip, &request.address)? {
            LimitVerdict::Allowed { .. } => {}
            LimitVerdict::RateLimited {
                scope,
                retry_after_sec,
            } => {
                return Err(FaucetError::RateLimited {
                    scope,
                    retry_after_sec,
                })
            }
        }
        self.wallet.assert_funds(&self.ledger).await?;
        let gas_price = self.ledger.gas_price().await?.unwrap_or(0);
        let txid = self
            .wallet
            .fund_sponsored(&self.ledger, &request.address, gas_price)
            .await?;
        Ok(json!({
            "txid": txid,
            "address": request.address,
            "amount": self.wallet.amount(),
            "chain_id": self.config.chain_id,
        }))
    }
}

fn respond(result: Result<Value, FaucetError>, config: &FaucetConfig) -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    if let Some(origin) = config.allowed_origins.first() {
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert("access-control-allow-origin", value);
        }
    }
    match result {
        Ok(value) => (StatusCode::OK, headers, Json(value)),
        Err(error) => {
            if let Some(retry) = error.retry_after_sec() {
                if let Ok(value) = HeaderValue::from_str(&retry.to_string()) {
                    headers.insert("retry-after", value);
                }
            }
            let body = json!({
                "error": error.code(),
                "message": error.to_string(),
                "retry_after_sec": error.retry_after_sec(),
            });
            let status = StatusCode::from_u16(error.http_status())
                .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            (status, headers, Json(body))
        }
    }
}

async fn fund_handler<E: StorageEngine + 'static>(
    State(state): State<Arc<FaucetState<E>>>,
    ClientIp { peer, forwarded }: ClientIp,
    Json(request): Json<FundRequest>,
) -> impl IntoResponse {
    let result = match resolve_client_ip(forwarded.as_deref(), peer, &state.config) {
        Ok(ip) => state.fund(&ip, &request).await,
        Err(error) => Err(error),
    };
    #[cfg(feature = "metrics")]
    if let Some(metrics) = state.metrics.as_ref() {
        metrics.record_faucet_health(result.is_ok());
    }
    respond(result, &state.config)
}

async fn status_handler<E: StorageEngine + 'static>(
    State(state): State<Arc<FaucetState<E>>>,
) -> impl IntoResponse {
    let result = state.status().await;
    #[cfg(feature = "metrics")]
    if let Some(metrics) = state.metrics.as_ref() {
        let healthy = result
            .as_ref()
            .ok()
            .and_then(|value| value.get("funds_available"))
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        metrics.record_faucet_health(healthy);
    }
    respond(result, &state.config)
}

async fn options_handler<E: StorageEngine + 'static>(
    State(state): State<Arc<FaucetState<E>>>,
) -> impl IntoResponse {
    let mut headers = HeaderMap::new();
    if let Some(origin) = state.config.allowed_origins.first() {
        if let Ok(value) = HeaderValue::from_str(origin) {
            headers.insert("access-control-allow-origin", value);
        }
    }
    headers.insert(
        "access-control-allow-methods",
        HeaderValue::from_static("GET, POST, OPTIONS"),
    );
    headers.insert(
        "access-control-allow-headers",
        HeaderValue::from_static("content-type"),
    );
    (StatusCode::NO_CONTENT, headers)
}

pub fn router<E: StorageEngine + 'static>(state: Arc<FaucetState<E>>) -> Router {
    Router::new()
        .route(
            "/fund",
            post(fund_handler::<E>).on(axum::routing::MethodFilter::OPTIONS, options_handler::<E>),
        )
        .route("/status", get(status_handler::<E>))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devnet_core::DEVNET_ONLY_MNEMONIC;
    use crate::test_support::TestDir;
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use strangecoin_storage::RocksDbEngine;
    use tower::ServiceExt;

    fn state_with(
        dir: &TestDir,
        node_chain: u32,
        balance: u64,
        trusted: bool,
    ) -> Arc<FaucetState<RocksDbEngine>> {
        let config = FaucetConfig {
            state_path: dir.path().join("state"),
            keystore_path: dir.path().join("hot.json"),
            amount_per_request: 1,
            min_balance: 5000,
            trusted_proxy_headers: trusted,
            trusted_proxy_cidrs: if trusted {
                vec!["127.0.0.1/32".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
        let ledger = Ledger::mock(node_chain);
        ledger
            .as_mock()
            .unwrap()
            .set_balance(&wallet.address().unwrap(), balance);
        let limiter =
            Arc::new(FaucetLimiter::open(dir.path().join("db"), Arc::new(|| 0), 1, 1).unwrap());
        Arc::new(FaucetState::new(
            config,
            ledger,
            wallet,
            limiter,
            Captcha::Disabled,
        ))
    }

    fn state(dir: &TestDir, node_chain: u32, balance: u64) -> Arc<FaucetState<RocksDbEngine>> {
        state_with(dir, node_chain, balance, false)
    }

    fn request_for(index: u32) -> FundRequest {
        FundRequest {
            address: crate::devnet_core::dev_account_address(index).unwrap(),
            captcha_token: None,
        }
    }

    fn request() -> FundRequest {
        request_for(1)
    }

    #[tokio::test]
    async fn chain_mismatch_is_fail_closed_before_any_submit() {
        let dir = TestDir::new("faucet_api_chain");
        let state = state(&dir, 1, 100_000);
        let error = state.fund("127.0.0.1", &request()).await.unwrap_err();
        assert!(matches!(error, FaucetError::ChainMismatch { .. }));
        assert!(state.ledger.as_mock().unwrap().submitted().is_empty());
    }

    #[tokio::test]
    async fn empty_wallet_is_fail_closed_before_any_submit() {
        let dir = TestDir::new("faucet_api_empty");
        let state = state(&dir, 3, 0);
        let error = state.fund("127.0.0.1", &request()).await.unwrap_err();
        assert!(matches!(error, FaucetError::WalletLow { .. }));
        assert!(state.ledger.as_mock().unwrap().submitted().is_empty());
    }

    #[tokio::test]
    async fn http_fund_twice_from_one_ip_returns_429_with_stable_error_body() {
        let dir = TestDir::new("faucet_api_http");
        let state = state(&dir, 3, 100_000);
        let app = router(state);
        let body = serde_json::to_string(&request()).unwrap();
        let mut responses = Vec::new();
        for _ in 0..2 {
            let request = Request::builder()
                .method("POST")
                .uri("/fund")
                .extension(ConnectInfo("127.0.0.1:1234".parse::<SocketAddr>().unwrap()))
                .header("content-type", "application/json")
                .body(Body::from(body.clone()))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            responses.push((status, serde_json::from_slice::<Value>(&bytes).unwrap()));
        }
        assert_eq!(responses[0].0, StatusCode::OK);
        assert!(responses[0].1.get("txid").is_some());
        assert_eq!(responses[1].0, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(responses[1].1["error"], "rate_limited");
        assert_eq!(responses[1].1["retry_after_sec"], 86_400);
    }

    #[tokio::test]
    async fn forwarded_clients_get_separate_daily_buckets() {
        let dir = TestDir::new("faucet_api_xff");
        let state = state_with(&dir, 3, 100_000, true);
        let app = router(state);
        for (index, client) in [1u32, 2].into_iter().zip(["203.0.113.1", "203.0.113.2"]) {
            let body = serde_json::to_string(&request_for(index)).unwrap();
            let request = Request::builder()
                .method("POST")
                .uri("/fund")
                .extension(ConnectInfo("127.0.0.1:1234".parse::<SocketAddr>().unwrap()))
                .header("content-type", "application/json")
                .header("x-forwarded-for", client)
                .body(Body::from(body))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "client {client} was limited"
            );
        }
    }

    #[tokio::test]
    async fn spoofed_forwarded_header_from_untrusted_peer_is_rejected() {
        let dir = TestDir::new("faucet_api_xff_spoof");
        let state = state_with(&dir, 3, 100_000, true);
        let app = router(state);
        let body = serde_json::to_string(&request()).unwrap();
        let request = Request::builder()
            .method("POST")
            .uri("/fund")
            .extension(ConnectInfo(
                "203.0.113.7:1234".parse::<SocketAddr>().unwrap(),
            ))
            .header("content-type", "application/json")
            .header("x-forwarded-for", "198.51.100.1")
            .body(Body::from(body))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["error"], "bad_proxy_headers");
    }

    #[tokio::test]
    async fn status_is_byte_identical_across_two_calls() {
        let dir = TestDir::new("faucet_api_status");
        let state = state(&dir, 3, 100_000);
        let app = router(state);
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let request = Request::builder()
                .uri("/status")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            bodies.push(to_bytes(response.into_body(), usize::MAX).await.unwrap());
        }
        assert_eq!(bodies[0], bodies[1]);
    }
}
