use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use prometheus::{
    Encoder, Gauge, Histogram, HistogramOpts, IntCounter, IntGauge, Registry, TextEncoder,
};

use crate::events::NodeEvent;

const LATENCY_BUCKETS: [f64; 6] = [0.001, 0.005, 0.01, 0.05, 0.25, 1.0];
const SCORE_BUCKETS: [(&str, f32); 5] = [
    ("lt_m1", -1.0),
    ("lt_0", 0.0),
    ("lt_025", 0.25),
    ("lt_05", 0.5),
    ("lt_1", 1.0),
];

fn counter(registry: &Registry, name: &str, help: &str) -> IntCounter {
    let metric = IntCounter::new(name, help).expect("metric name");
    registry
        .register(Box::new(metric.clone()))
        .expect("metric registration");
    metric
}

fn gauge(registry: &Registry, name: &str, help: &str) -> Gauge {
    let metric = Gauge::new(name, help).expect("metric name");
    registry
        .register(Box::new(metric.clone()))
        .expect("metric registration");
    metric
}

fn int_gauge(registry: &Registry, name: &str, help: &str) -> IntGauge {
    let metric = IntGauge::new(name, help).expect("metric name");
    registry
        .register(Box::new(metric.clone()))
        .expect("metric registration");
    metric
}

fn histogram(registry: &Registry, name: &str, help: &str, buckets: &[f64]) -> Histogram {
    let opts = HistogramOpts::new(name, help).buckets(buckets.to_vec());
    let metric = Histogram::with_opts(opts).expect("metric name and buckets");
    registry
        .register(Box::new(metric.clone()))
        .expect("metric registration");
    metric
}

struct Handles {
    peers_connected: IntGauge,
    peers_known: IntGauge,
    peers_banned: IntGauge,
    peer_score_buckets: Vec<IntGauge>,
    peer_bans: IntCounter,
    peer_warns: IntCounter,
    mempool_txs: IntGauge,
    mempool_evictions: IntCounter,
    blocks_applied: IntCounter,
    reorgs: IntCounter,
    tx_accepted: IntCounter,
    tx_rejected: IntCounter,
    mining_finished: IntCounter,
    state_persisted: IntCounter,
    tip_height: IntGauge,
    block_time: Gauge,
    gas_tip: IntGauge,
    cache_hits: IntGauge,
    cache_misses: IntGauge,
    cache_capacity: IntGauge,
    cf_sizes: Vec<IntGauge>,
    rpc_requests: IntCounter,
    rpc_errors: IntCounter,
    rpc_latency: Histogram,
    mcp_requests: IntCounter,
    mcp_errors: IntCounter,
    mcp_latency: Histogram,
    acp_accepted: IntCounter,
    acp_rejected: IntCounter,
    acp_latency: Histogram,
    sync_rounds: IntCounter,
    indexer_cursor: IntGauge,
    indexer_available: IntGauge,
    faucet_available: IntGauge,
    tip_lag_blocks: IntGauge,
    sync_status: IntGauge,
}

pub struct MetricsContext {
    pub blockchain: Arc<crate::BlockchainFacade>,
    pub peers: Arc<strangecoin_net::PeerManager>,
    pub storage: Arc<dyn strangecoin_storage::StorageEngine>,
    #[cfg(all(feature = "indexer", feature = "net"))]
    pub indexer: Option<Arc<strangecoin_indexer::store::IndexerStore>>,
}

pub struct Metrics {
    registry: Registry,
    handles: Handles,
    context: OnceLock<MetricsContext>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        let registry = Registry::new();
        let cf_sizes = strangecoin_storage::Cf::ALL
            .iter()
            .map(|cf| {
                int_gauge(
                    &registry,
                    &format!("strangecoin_storage_cf_{}_size_bytes", cf.name()),
                    "Estimated live data size of a column family",
                )
            })
            .collect();
        let handles = Handles {
            peers_connected: int_gauge(
                &registry,
                "strangecoin_peers_connected",
                "Currently connected P2P peers",
            ),
            peers_known: int_gauge(
                &registry,
                "strangecoin_peers_known",
                "Peers in the persistent peer store",
            ),
            peers_banned: int_gauge(
                &registry,
                "strangecoin_peers_banned",
                "Currently banned peers",
            ),
            peer_score_buckets: SCORE_BUCKETS
                .iter()
                .map(|(label, _)| {
                    int_gauge(
                        &registry,
                        &format!("strangecoin_peer_score_bucket_{label}"),
                        "Cumulative count of peer scores below a fixed threshold",
                    )
                })
                .collect(),
            peer_bans: counter(
                &registry,
                "strangecoin_peer_bans_total",
                "New bans reported by peer maintenance",
            ),
            peer_warns: counter(
                &registry,
                "strangecoin_peer_warns_total",
                "Warnings reported by peer maintenance",
            ),
            mempool_txs: int_gauge(
                &registry,
                "strangecoin_mempool_txs",
                "Transactions currently in the mempool",
            ),
            mempool_evictions: counter(
                &registry,
                "strangecoin_mempool_evictions_total",
                "Transactions replaced by RBF",
            ),
            blocks_applied: counter(
                &registry,
                "strangecoin_blocks_applied_total",
                "Blocks applied since start",
            ),
            reorgs: counter(
                &registry,
                "strangecoin_reorgs_total",
                "Reorganizations since start",
            ),
            tx_accepted: counter(
                &registry,
                "strangecoin_tx_accepted_total",
                "Transactions accepted since start",
            ),
            tx_rejected: counter(
                &registry,
                "strangecoin_tx_rejected_total",
                "Transactions rejected since start",
            ),
            mining_finished: counter(
                &registry,
                "strangecoin_mining_finished_total",
                "Completed mining rounds since start",
            ),
            state_persisted: counter(
                &registry,
                "strangecoin_state_persisted_total",
                "State persistence events since start",
            ),
            tip_height: int_gauge(
                &registry,
                "strangecoin_tip_height",
                "Local chain tip height",
            ),
            block_time: gauge(
                &registry,
                "strangecoin_block_time_seconds",
                "Timestamp delta between the last two blocks",
            ),
            gas_tip: int_gauge(
                &registry,
                "strangecoin_gas_used_tip",
                "Gas used by the tip block",
            ),
            cache_hits: int_gauge(
                &registry,
                "strangecoin_storage_cache_hits",
                "Block/tx cache hits since engine open",
            ),
            cache_misses: int_gauge(
                &registry,
                "strangecoin_storage_cache_misses",
                "Block/tx cache misses since engine open",
            ),
            cache_capacity: int_gauge(
                &registry,
                "strangecoin_storage_cache_capacity",
                "Block/tx LRU capacity (0 = disabled)",
            ),
            cf_sizes,
            rpc_requests: counter(
                &registry,
                "strangecoin_rpc_requests_total",
                "Dispatched JSON-RPC requests since start",
            ),
            rpc_errors: counter(
                &registry,
                "strangecoin_rpc_errors_total",
                "Failed JSON-RPC requests since start",
            ),
            rpc_latency: histogram(
                &registry,
                "strangecoin_rpc_request_duration_seconds",
                "JSON-RPC request latency",
                &LATENCY_BUCKETS,
            ),
            mcp_requests: counter(
                &registry,
                "strangecoin_mcp_requests_total",
                "MCP requests since start",
            ),
            mcp_errors: counter(
                &registry,
                "strangecoin_mcp_errors_total",
                "Failed MCP requests since start",
            ),
            mcp_latency: histogram(
                &registry,
                "strangecoin_mcp_request_duration_seconds",
                "MCP request latency",
                &LATENCY_BUCKETS,
            ),
            acp_accepted: counter(
                &registry,
                "strangecoin_acp_accepted_total",
                "Accepted ACP messages since start",
            ),
            acp_rejected: counter(
                &registry,
                "strangecoin_acp_rejected_total",
                "Rejected ACP messages since start",
            ),
            acp_latency: histogram(
                &registry,
                "strangecoin_acp_duration_seconds",
                "ACP handler latency",
                &LATENCY_BUCKETS,
            ),
            sync_rounds: counter(
                &registry,
                "strangecoin_sync_rounds_total",
                "Completed sync rounds since start",
            ),
            indexer_cursor: int_gauge(
                &registry,
                "strangecoin_indexer_cursor_height",
                "Last indexed block height",
            ),
            indexer_available: int_gauge(
                &registry,
                "strangecoin_indexer_available",
                "1 when the indexer handle is attached",
            ),
            faucet_available: int_gauge(
                &registry,
                "strangecoin_faucet_available",
                "1 after the last observed healthy faucet check in this process (0: no faucet handle attached)",
            ),
            tip_lag_blocks: int_gauge(
                &registry,
                "strangecoin_tip_lag_blocks",
                "max(0, remote tip height - local tip height) from the last sync round",
            ),
            sync_status: int_gauge(
                &registry,
                "strangecoin_sync_status",
                "Sync state: 0=idle, 1=bootstrapping, 2=synced, 3=stale (NodeEvent::SyncProgress)",
            ),
        };
        Self {
            registry,
            handles,
            context: OnceLock::new(),
        }
    }

    pub fn attach(&self, context: MetricsContext) -> bool {
        self.context.set(context).is_ok()
    }

    pub fn record_event(&self, event: &NodeEvent) {
        match event {
            NodeEvent::BlockApplied { .. } => self.handles.blocks_applied.inc(),
            NodeEvent::BlockReorged { .. } => self.handles.reorgs.inc(),
            NodeEvent::TxAccepted { .. } => self.handles.tx_accepted.inc(),
            NodeEvent::TxRejected { reason, .. } => {
                self.handles.tx_rejected.inc();
                if reason == crate::events::REASON_REPLACED {
                    self.handles.mempool_evictions.inc();
                }
            }
            NodeEvent::MiningStarted => {}
            NodeEvent::MiningFinished => self.handles.mining_finished.inc(),
            NodeEvent::PeerScoreChanged { .. } => {}
            NodeEvent::StatePersisted { .. } => self.handles.state_persisted.inc(),
            // S5-core-P02: one-shot governance event; no new metric series.
            NodeEvent::TailEmissionActivated { .. } => {}
            // S5-mcp-P02: UserOp lifecycle feeds MCP subscriptions, not metrics.
            NodeEvent::UserOpLifecycle { .. } => {}
            NodeEvent::SyncProgress {
                local_height,
                remote_height,
                status,
            } => {
                let lag = remote_height
                    .map(|remote| remote.saturating_sub(*local_height))
                    .unwrap_or(0);
                self.handles.tip_lag_blocks.set(lag as i64);
                self.handles.sync_status.set(status.as_code());
            }
            #[cfg(feature = "indexer")]
            NodeEvent::AcpActivity { .. } => {}
            #[cfg(feature = "indexer")]
            NodeEvent::AcpLifecycle { .. } => {}
        }
    }

    pub fn record_peer_tick(&self, report: &strangecoin_net::TickReport) {
        self.handles.peer_bans.inc_by(report.newly_banned as u64);
        self.handles.peer_warns.inc_by(report.warned as u64);
    }

    pub fn record_sync_round(&self) {
        self.handles.sync_rounds.inc();
    }

    /// BF-S4-P04: observation-only feeder for the faucet health check. Gauges
    /// are process-local; with no feeder attached the value stays 0 and the
    /// metric help text says why (no fabricated health).
    pub fn record_faucet_health(&self, available: bool) {
        self.handles.faucet_available.set(i64::from(available));
    }

    /// BF-S4-P04: direct sync-state feeder (tests and in-process adapters).
    pub fn record_sync_state(
        &self,
        local_height: u64,
        remote_height: Option<u64>,
        status: crate::events::SyncStatus,
    ) {
        let lag = remote_height
            .map(|remote| remote.saturating_sub(local_height))
            .unwrap_or(0);
        self.handles.tip_lag_blocks.set(lag as i64);
        self.handles.sync_status.set(status.as_code());
    }

    fn refresh(&self) {
        let Some(context) = self.context.get() else {
            return;
        };
        let peers = context.peers.all_peers_sorted();
        self.handles.peers_known.set(peers.len() as i64);
        self.handles
            .peers_connected
            .set(context.peers.connected_peers().len() as i64);
        self.handles.peers_banned.set(
            peers
                .iter()
                .filter(|peer| context.peers.is_banned(&peer.node_id))
                .count() as i64,
        );
        for gauge in &self.handles.peer_score_buckets {
            gauge.set(0);
        }
        for peer in peers.iter().take(1024) {
            for (index, (_, threshold)) in SCORE_BUCKETS.iter().enumerate() {
                if peer.score < *threshold {
                    self.handles.peer_score_buckets[index].inc();
                }
            }
        }
        let chain = context.blockchain.chain_snapshot();
        self.handles
            .tip_height
            .set(chain.len().saturating_sub(1) as i64);
        if chain.len() >= 2 {
            let delta = chain[chain.len() - 1]
                .timestamp
                .saturating_sub(chain[chain.len() - 2].timestamp);
            self.handles.block_time.set(delta as f64);
        }
        self.handles
            .mempool_txs
            .set(context.blockchain.mempool_len() as i64);
        let gas: u64 = context
            .blockchain
            .tip_receipts()
            .iter()
            .map(|receipt| receipt.gas_used)
            .sum();
        self.handles.gas_tip.set(gas as i64);
        if let Some(stats) = context.storage.cache_stats() {
            self.handles.cache_capacity.set(stats.capacity as i64);
            self.handles.cache_hits.set(stats.hits as i64);
            self.handles.cache_misses.set(stats.misses as i64);
        }
        for (index, cf) in strangecoin_storage::Cf::ALL.iter().enumerate() {
            if let Some(size) = context.storage.cf_size_bytes(*cf) {
                self.handles.cf_sizes[index].set(size as i64);
            }
        }
        #[cfg(all(feature = "indexer", feature = "net"))]
        if let Some(store) = context.indexer.as_ref() {
            self.handles.indexer_available.set(1);
            if let Ok((height, _)) = store.cursor() {
                self.handles.indexer_cursor.set(height as i64);
            }
        } else {
            self.handles.indexer_available.set(0);
        }
        #[cfg(not(all(feature = "indexer", feature = "net")))]
        {
            self.handles.indexer_available.set(0);
            self.handles.indexer_cursor.set(0);
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        self.refresh();
        let mut buffer = Vec::new();
        TextEncoder::new()
            .encode(&self.registry.gather(), &mut buffer)
            .expect("prometheus text encoding");
        buffer
    }

    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/metrics", get(handle_metrics))
            .with_state(Arc::clone(self))
    }

    pub async fn serve(self: Arc<Self>, addr: std::net::SocketAddr, shutdown: Arc<AtomicBool>) {
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(err) => {
                tracing::error!(target = "metrics", %err, "cannot bind metrics listener");
                return;
            }
        };
        tracing::info!(target = "metrics", %addr, "metrics listener enabled (opt-in)");
        let router = self.router();
        let _ = axum::serve(listener, router.into_make_service())
            .with_graceful_shutdown(wait_shutdown(shutdown))
            .await;
    }

    #[cfg(test)]
    fn fixture() -> Self {
        Self::new()
    }
}

async fn wait_shutdown(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn handle_metrics(State(metrics): State<Arc<Metrics>>) -> Response {
    let body = String::from_utf8(metrics.encode()).expect("utf8 metrics exposition");
    (
        axum::http::StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        body,
    )
        .into_response()
}

pub fn spawn_event_bridge(
    metrics: Arc<Metrics>,
    bus: Arc<crate::events::EventBus>,
    shutdown: Arc<AtomicBool>,
) {
    let mut receiver = bus.subscribe_async(256);
    tokio::spawn(async move {
        loop {
            if shutdown.load(Ordering::Relaxed) {
                return;
            }
            tokio::select! {
                event = receiver.recv() => match event {
                    Some(event) => metrics.record_event(&event),
                    None => return,
                },
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
        }
    });
}

#[cfg(feature = "rpc")]
impl strangecoin_api::RequestMetrics for Metrics {
    fn record(&self, ok: bool, elapsed: Duration) {
        if ok {
            self.handles.rpc_requests.inc();
        } else {
            self.handles.rpc_errors.inc();
        }
        self.handles.rpc_latency.observe(elapsed.as_secs_f64());
    }
}

#[cfg(feature = "mcp")]
impl strangecoin_mcp::RequestMetrics for Metrics {
    fn record(&self, ok: bool, elapsed: Duration) {
        if ok {
            self.handles.mcp_requests.inc();
        } else {
            self.handles.mcp_errors.inc();
        }
        self.handles.mcp_latency.observe(elapsed.as_secs_f64());
    }
}

#[cfg(feature = "net")]
impl strangecoin_net::AcpMetricsSink for Metrics {
    fn record(&self, ok: bool, elapsed: Duration) {
        if ok {
            self.handles.acp_accepted.inc();
        } else {
            self.handles.acp_rejected.inc();
        }
        self.handles.acp_latency.observe(elapsed.as_secs_f64());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposition_is_deterministic_and_counters_grow() {
        let metrics = Metrics::fixture();
        metrics.record_event(&NodeEvent::BlockApplied {
            height: 1,
            hash: String::new(),
        });
        metrics.record_event(&NodeEvent::BlockApplied {
            height: 2,
            hash: String::new(),
        });
        metrics.record_event(&NodeEvent::TxRejected {
            txid: String::new(),
            reason: crate::events::REASON_REPLACED.to_string(),
        });
        let first = String::from_utf8(metrics.encode()).unwrap();
        let second = String::from_utf8(metrics.encode()).unwrap();
        assert_eq!(first, second);
        assert!(first.contains("strangecoin_blocks_applied_total 2"));
        assert!(first.contains("strangecoin_mempool_evictions_total 1"));
        assert!(first.contains("strangecoin_faucet_available 0"));
        assert!(first.contains("strangecoin_tip_lag_blocks 0"));
        assert!(first.contains("strangecoin_sync_status 0"));
    }

    #[test]
    fn sync_event_drives_lag_and_status() {
        let metrics = Metrics::fixture();
        metrics.record_event(&NodeEvent::SyncProgress {
            local_height: 10,
            remote_height: Some(14),
            status: crate::events::SyncStatus::Stale,
        });
        let body = String::from_utf8(metrics.encode()).unwrap();
        assert!(body.contains("strangecoin_tip_lag_blocks 4"));
        assert!(body.contains("strangecoin_sync_status 3"));

        metrics.record_sync_state(14, None, crate::events::SyncStatus::Synced);
        let body = String::from_utf8(metrics.encode()).unwrap();
        assert!(body.contains("strangecoin_tip_lag_blocks 0"));
        assert!(body.contains("strangecoin_sync_status 2"));
    }

    #[test]
    fn faucet_health_feeder_changes_the_gauge() {
        let metrics = Metrics::fixture();
        assert!(String::from_utf8(metrics.encode())
            .unwrap()
            .contains("strangecoin_faucet_available 0"));
        metrics.record_faucet_health(true);
        assert!(String::from_utf8(metrics.encode())
            .unwrap()
            .contains("strangecoin_faucet_available 1"));
        metrics.record_faucet_health(false);
        assert!(String::from_utf8(metrics.encode())
            .unwrap()
            .contains("strangecoin_faucet_available 0"));
    }
}
