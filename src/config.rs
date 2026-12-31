use crate::error::StrangecoinError;
use crate::storage::PruningConfig;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum NodeMode {
    #[default]
    Full,
    Light,
    Archival,
}

/// `[node]` table of `config.toml` (S3-P12, ADR-0025).
///
/// Replaces the Stage 0-2 top-level `node_mode` key: ADR-0025 fixes the
/// surface as `[node] mode`, and archival mode finally carries behavior
/// (it bypasses the `state_history` sweep — `strangecoin_storage::
/// pruning::sweep`). A leftover top-level `node_mode = ...` line is
/// ignored with a warning at [`Config::load`] (the `storage.engine`
/// precedent, S3-P08) — the key never had behavior before S3-P12, so no
/// setting is silently lost.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NodeConfig {
    /// `"full"` (default) — prunes `state_history` per `[pruning]`;
    /// `"light"` — sweeps like full (no separate pruning semantics);
    /// `"archival"` — keeps all history (ADR-0025 archival node).
    #[serde(default)]
    pub mode: NodeMode,
}

/// `[mcp]` table of `config.toml` (AI-P02, ADR-0029, spec
/// `docs/spec/mcp_server.md` §4.2).
///
/// The stdio transport is *not* started from this table — a running node
/// shares stdout with its logs, so stdio MCP runs only in the dedicated
/// `--mcp-stdio` child-process mode (spec §4.1). This table drives the
/// in-process HTTP+SSE listener.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    /// Master switch for the in-process HTTP+SSE endpoint. Default `false`:
    /// a scaffold default of `true` would bind a port no operator asked
    /// for (the spec §4.2 example shows `enabled = true` on an explicitly
    /// configured node).
    #[serde(default)]
    pub enabled: bool,
    /// `"stdio"` | `"http-sse"` | `"both"` (spec §4.2). Only the HTTP side
    /// has an effect in-process; stdio is flag-driven (`--mcp-stdio`).
    #[serde(default = "default_mcp_transport")]
    pub transport: String,
    /// Bind address of the HTTP+SSE listener (spec §4.2 example).
    #[serde(default = "default_mcp_listen")]
    pub http_listen: String,
    /// Maximum page size for paginated resources/history (AI-P07, ADR-0029
    /// amendment 13). Bounded at load: larger requests get a typed error.
    #[serde(default = "default_mcp_max_page")]
    pub max_page: usize,
    /// Opt-in 2025-03-26 streamable HTTP surface (`POST|GET|DELETE
    /// /mcp/stream`, ADR-0029 amendment 16). Default off: legacy stdio and
    /// HTTP+SSE clients are unaffected.
    #[serde(default)]
    pub streamable_http: bool,
}

fn default_mcp_transport() -> String {
    "both".into()
}

fn default_mcp_listen() -> String {
    "127.0.0.1:9001".into()
}

fn default_mcp_max_page() -> usize {
    64
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            transport: default_mcp_transport(),
            http_listen: default_mcp_listen(),
            max_page: default_mcp_max_page(),
            streamable_http: false,
        }
    }
}

impl McpConfig {
    /// Should the running node spawn the HTTP+SSE listener?
    pub fn http_enabled(&self) -> bool {
        self.enabled && matches!(self.transport.as_str(), "http-sse" | "both")
    }
}

/// `[rpc]` table of `config.toml` (S4-core-P01, `docs/spec/rpc_api.md`).
///
/// Opt-in (`enabled = false`): a public JSON-RPC port must never be opened
/// by an unsuspecting node. Loopback-only binding is deliberate — exposing
/// it to a network requires an operator-supplied reverse proxy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcConfig {
    /// Master switch for the HTTP + WS listeners.
    #[serde(default)]
    pub enabled: bool,
    /// HTTP JSON-RPC port (default 8545).
    #[serde(default = "default_rpc_http_port")]
    pub http_port: u16,
    /// WebSocket subscription port (default 8546).
    #[serde(default = "default_rpc_ws_port")]
    pub ws_port: u16,
    /// Concurrent connections across both transports.
    #[serde(default = "default_rpc_max_connections")]
    pub max_connections: usize,
    /// Per-request timeout in milliseconds.
    #[serde(default = "default_rpc_request_timeout_ms")]
    pub request_timeout_ms: u64,
    /// Sustained token-bucket budget per client IP (requests/minute).
    #[serde(default = "default_rpc_requests_per_minute")]
    pub requests_per_minute: u32,
    /// AI-P06: opt-in `agent_*` listener (separate from the `eth_*`/`sc_*`
    /// port). Requires `enabled = true` as well.
    #[serde(default)]
    pub agent_enabled: bool,
    /// Loopback port of the `agent_*` JSON-RPC listener (default 9002).
    #[serde(default = "default_rpc_agent_port")]
    pub agent_port: u16,
    /// `none` (node holds no agent signing key) or `node_seed` (deterministic
    /// session subkeys HKDF-derived from the node's long-term seed). Never a
    /// secret value: keys stay under `keystore/node/`.
    #[serde(default = "default_rpc_agent_signer")]
    pub agent_signer: String,
    /// Deployed `BatchExecutor` address for `agent_signAndSubmitBatch`;
    /// empty means a typed configuration error (no fabricated txid).
    #[serde(default)]
    pub agent_batch_executor: String,
    /// Session lifetime in block heights (height-based TTL, no wall clock).
    #[serde(default = "default_rpc_agent_ttl_blocks")]
    pub agent_ttl_blocks: u64,
}

fn default_rpc_http_port() -> u16 {
    8545
}

fn default_rpc_ws_port() -> u16 {
    8546
}

fn default_rpc_max_connections() -> usize {
    100
}

fn default_rpc_request_timeout_ms() -> u64 {
    5_000
}

fn default_rpc_requests_per_minute() -> u32 {
    600
}

fn default_rpc_agent_port() -> u16 {
    9002
}

fn default_rpc_agent_signer() -> String {
    "none".to_owned()
}

fn default_rpc_agent_ttl_blocks() -> u64 {
    3_600
}

impl Default for RpcConfig {
    fn default() -> Self {
        RpcConfig {
            enabled: false,
            http_port: default_rpc_http_port(),
            ws_port: default_rpc_ws_port(),
            max_connections: default_rpc_max_connections(),
            request_timeout_ms: default_rpc_request_timeout_ms(),
            requests_per_minute: default_rpc_requests_per_minute(),
            agent_enabled: false,
            agent_port: default_rpc_agent_port(),
            agent_signer: default_rpc_agent_signer(),
            agent_batch_executor: String::new(),
            agent_ttl_blocks: default_rpc_agent_ttl_blocks(),
        }
    }
}

impl RpcConfig {
    /// Map onto the API crate's transport config (loopback only).
    #[cfg(feature = "rpc")]
    pub fn server_config(&self) -> strangecoin_api::RpcServerConfig {
        strangecoin_api::RpcServerConfig {
            http_addr: SocketAddr::from(([127, 0, 0, 1], self.http_port)),
            ws_addr: SocketAddr::from(([127, 0, 0, 1], self.ws_port)),
            max_connections: self.max_connections,
            requests_per_minute: self.requests_per_minute,
            request_timeout_ms: self.request_timeout_ms,
            max_batch_size: 64,
        }
    }
}

/// `[explorer]` table of `config.toml` (S4-core-P05,
/// `docs/spec/explorer_api.yaml`). Opt-in and loopback-only: a read-only REST
/// surface must never be opened by an unsuspecting node; reverse-proxy TLS and
/// a public CORS allowlist are operator decisions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplorerConfig {
    #[serde(default)]
    pub enabled: bool,
    /// HTTP REST port (default 8547; distinct from RPC's 8545/8546).
    #[serde(default = "default_explorer_http_port")]
    pub http_port: u16,
    /// Sustained per-IP request budget (requests/minute).
    #[serde(default = "default_explorer_requests_per_minute")]
    pub requests_per_minute: u32,
    /// Page-size cap (1..=100).
    #[serde(default = "default_explorer_max_limit")]
    pub max_limit: usize,
    /// Bounded height window for address scans until S4-core-P07 lands.
    #[serde(default = "default_explorer_scan_blocks")]
    pub scan_blocks: u64,
    /// Explicit CORS allowlist; empty disables CORS headers entirely.
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// Cache lifetime for content-addressed (height/txid) responses.
    #[serde(default = "default_explorer_cache_max_age_secs")]
    pub cache_max_age_secs: u64,
    /// Timeout budget for the read-only `call` proxy (milliseconds).
    #[serde(default = "default_explorer_call_timeout_ms")]
    pub call_timeout_ms: u64,
}

fn default_explorer_http_port() -> u16 {
    8547
}

fn default_explorer_requests_per_minute() -> u32 {
    600
}

fn default_explorer_max_limit() -> usize {
    20
}

fn default_explorer_scan_blocks() -> u64 {
    1_000
}

fn default_explorer_cache_max_age_secs() -> u64 {
    3_600
}

fn default_explorer_call_timeout_ms() -> u64 {
    5_000
}

impl Default for ExplorerConfig {
    fn default() -> Self {
        ExplorerConfig {
            enabled: false,
            http_port: default_explorer_http_port(),
            requests_per_minute: default_explorer_requests_per_minute(),
            max_limit: default_explorer_max_limit(),
            scan_blocks: default_explorer_scan_blocks(),
            allowed_origins: Vec::new(),
            cache_max_age_secs: default_explorer_cache_max_age_secs(),
            call_timeout_ms: default_explorer_call_timeout_ms(),
        }
    }
}

impl ExplorerConfig {
    /// Map onto the API crate's transport config (loopback only).
    #[cfg(feature = "explorer")]
    pub fn server_config(&self) -> strangecoin_api::explorer::ExplorerConfig {
        strangecoin_api::explorer::ExplorerConfig {
            listen_addr: SocketAddr::from(([127, 0, 0, 1], self.http_port)),
            requests_per_minute: self.requests_per_minute,
            max_limit: self.max_limit,
            scan_blocks: self.scan_blocks,
            allowed_origins: self.allowed_origins.clone(),
            cache_max_age_secs: self.cache_max_age_secs,
            call_timeout_ms: self.call_timeout_ms,
        }
    }
}

/// `[indexer]` table of `config.toml` (S4-core-P07, ADR-0024 Amendment B).
/// Opt-in and loopback-only: the indexer opens a second RocksDB and binds a
/// GraphQL listener; neither is safe to start implicitly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexerConfig {
    #[serde(default)]
    pub enabled: bool,
    /// GraphQL HTTP/WS port (default 8550; distinct from RPC 8545/8546 and
    /// explorer 8547).
    #[serde(default = "default_indexer_http_port")]
    pub http_port: u16,
    /// Separate RocksDB path — never the node's `storage.path`.
    #[serde(default = "default_indexer_path")]
    pub path: PathBuf,
    /// Maximum GraphQL page size (1..=1000).
    #[serde(default = "default_indexer_max_page")]
    pub max_page: usize,
    /// Deployed BatchExecutor address; empty disables batch recognition.
    #[serde(default)]
    pub batch_executor: String,
    /// Hot-wallet addresses whose outgoing transfers are faucet fundings.
    #[serde(default)]
    pub faucet_addresses: Vec<String>,
    /// Declarative subgraph mapping files (or directories containing
    /// `*.toml`), loaded and validated before the indexer starts.
    #[serde(default)]
    pub subgraph_mappings: Vec<PathBuf>,
}

fn default_indexer_http_port() -> u16 {
    8550
}

fn default_indexer_path() -> PathBuf {
    PathBuf::from("./data/indexer")
}

fn default_indexer_max_page() -> usize {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_metrics_port")]
    pub port: u16,
    /// BF-S4-P04: optional OTLP/gRPC collector endpoint (e.g.
    /// `http://127.0.0.1:4317`). `None` keeps the local span ring only.
    #[serde(default)]
    pub otlp_endpoint: Option<String>,
}

fn default_metrics_port() -> u16 {
    9595
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: default_metrics_port(),
            otlp_endpoint: None,
        }
    }
}

impl MetricsConfig {
    pub fn listen_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.port))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub snapshot_peers: Vec<SocketAddr>,
    #[serde(default = "default_snapshot_max_age_blocks")]
    pub max_age_blocks: u64,
    /// S4-res-P02: in-memory witness LRU capacity on a full node. `0` = off;
    /// the cache is keyed by block hash (content-addressed), so eviction
    /// cannot change a verification result.
    #[serde(default = "default_witness_cache_capacity")]
    pub witness_cache_capacity: usize,
    /// S4-res-P03: advertise/serve the stateless-VM witness v2 codec. Still
    /// gated by `enabled` (v1 witnesses keep working for v1-only peers).
    #[serde(default = "default_witness_v2_enabled")]
    pub witness_v2_enabled: bool,
}

fn default_snapshot_max_age_blocks() -> u64 {
    1000
}

fn default_witness_cache_capacity() -> usize {
    1024
}

fn default_witness_v2_enabled() -> bool {
    true
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            snapshot_peers: Vec::new(),
            max_age_blocks: default_snapshot_max_age_blocks(),
            witness_cache_capacity: default_witness_cache_capacity(),
            witness_v2_enabled: default_witness_v2_enabled(),
        }
    }
}

impl Default for IndexerConfig {
    fn default() -> Self {
        IndexerConfig {
            enabled: false,
            http_port: default_indexer_http_port(),
            path: default_indexer_path(),
            max_page: default_indexer_max_page(),
            batch_executor: String::new(),
            faucet_addresses: Vec::new(),
            subgraph_mappings: Vec::new(),
        }
    }
}

/// ACP (Agent Communication Protocol) operator surface — AI-P03, ADR-0030
/// `[acp]` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcpConfig {
    /// Deployed `EscrowVault` address (bech32 on this network). Empty =
    /// escrow-referencing ACP messages (`ACP_TASK`/`ACP_SETTLE`/
    /// `ACP_REVOKE`) reject locally without peer-score damage — the node
    /// cannot verify an escrow it has no vault address for (ADR-0030
    /// amendment). `validate()` checks the address decodes and sits on
    /// `network_id`.
    #[serde(default)]
    pub escrow_contract: String,
    /// Height cadence of the AI-P08 timeout sweep: the net handler runs
    /// `sweep_timeouts_at(tip, cadence)` and only acts when
    /// `tip % cadence == 0`. Zero disables the sweep (honest no-op).
    #[serde(default = "default_acp_lifecycle_sweep_every_blocks")]
    pub lifecycle_sweep_every_blocks: u64,
    /// Third-peer gossip relay **forwarding** (S5-acp-P01, ADR-0034;
    /// BF-S5-012 / Amendment A). Default off: a node advertises
    /// `Capability::AcpRelay` and forwards signed ACP envelopes only when
    /// explicitly enabled here (config.toml + restart). Receiving final-hop
    /// frames addressed to local agents is always on via
    /// `Capability::AcpRelayRecipient` and does not require this flag.
    #[serde(default)]
    pub relay_enabled: bool,
}

fn default_acp_lifecycle_sweep_every_blocks() -> u64 {
    10
}

impl Default for AcpConfig {
    fn default() -> Self {
        Self {
            escrow_contract: String::new(),
            lifecycle_sweep_every_blocks: default_acp_lifecycle_sweep_every_blocks(),
            relay_enabled: false,
        }
    }
}

impl AcpConfig {
    /// `Some(address)` when a vault is configured, `None` when empty — the
    /// shape `Node` stores.
    pub fn contract_option(&self) -> Option<String> {
        if self.escrow_contract.is_empty() {
            None
        } else {
            Some(self.escrow_contract.clone())
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    #[serde(default = "default_ui_theme")]
    pub theme: String,
    #[serde(default = "default_ui_locale")]
    pub locale: String,
}

fn default_ui_theme() -> String {
    "system".into()
}

fn default_ui_locale() -> String {
    "en".into()
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: default_ui_theme(),
            locale: default_ui_locale(),
        }
    }
}

/// Threshold-encryption mempool surface (S5-core-P04, ADR-0040 `[mempool]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MempoolConfig {
    /// Opt-in sealed path; default off. Consensus activation still requires
    /// SCIP-5 (`consensus_version >= 4`); mainnet fails closed at load time.
    #[serde(default)]
    pub encrypted_mode: bool,
}

/// Account abstraction operator surface (S5-core-P05, ADR-0041 `[aa]`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AaConfig {
    /// Opt-in bundler / UserOp pool. Default off; enabling is a config.toml +
    /// restart operation (never a live toggle). SCIP-6 activation is still
    /// required per height (`consensus_version >= 5`).
    #[serde(default)]
    pub bundler_enabled: bool,
}

/// Paymaster operator surface (S5-core-P06, ADR-0032 `[paymaster]`).
///
/// Opt-in (`enabled = false`): agent sponsorship stays fail-closed until an
/// operator explicitly configures a contract and restarts the node (never a
/// live toggle). Quota windows are height-based — no wall clock enters any
/// sponsorship decision (V-21 determinism).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaymasterConfig {
    /// Master switch for `agent_sponsorTx`. Default off; enabling is a
    /// config.toml + restart operation.
    #[serde(default)]
    pub enabled: bool,
    /// Paymaster contract holding on-chain agent deposits (ADR-0032 §2).
    #[serde(default = "default_paymaster_contract")]
    pub contract: String,
    /// Length of one height window for the per-agent quota (default: the
    /// SCIP window of 2016 blocks).
    #[serde(default = "default_paymaster_quota_window_blocks")]
    pub quota_window_blocks: u64,
    /// Maximum sponsored operations per agent per height window.
    #[serde(default = "default_paymaster_per_agent_quota")]
    pub per_agent_quota: u64,
    /// Maximum declared gas of a sponsored UserOperation.
    #[serde(default = "default_paymaster_max_gas_per_op")]
    pub max_gas_per_op: u64,
    /// Minimum on-chain deposit required before sponsorship. Never below the
    /// consensus floor `strangecoin_core::aa::PAYMASTER_DEPOSIT_FLOOR`.
    #[serde(default = "default_paymaster_deposit_floor")]
    pub deposit_floor: u64,
    /// Agent ids/addresses allowed to request sponsorship (empty = deny all).
    #[serde(default)]
    pub whitelist: Vec<String>,
    /// Hex method selectors allowed for sponsorship (empty = deny all).
    #[serde(default)]
    pub allowed_methods: Vec<String>,
    /// Per-minute rate limit for sponsored operations (V-48 mitigation #2).
    #[serde(default = "default_paymaster_rate_limit_per_minute")]
    pub rate_limit_per_minute: u64,
}

fn default_paymaster_contract() -> String {
    "sc1paymaster".into()
}

fn default_paymaster_quota_window_blocks() -> u64 {
    2016
}

fn default_paymaster_per_agent_quota() -> u64 {
    10
}

fn default_paymaster_max_gas_per_op() -> u64 {
    500_000
}

fn default_paymaster_deposit_floor() -> u64 {
    strangecoin_core::aa::PAYMASTER_DEPOSIT_FLOOR
}

fn default_paymaster_rate_limit_per_minute() -> u64 {
    60
}

impl Default for PaymasterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            contract: default_paymaster_contract(),
            quota_window_blocks: default_paymaster_quota_window_blocks(),
            per_agent_quota: default_paymaster_per_agent_quota(),
            max_gas_per_op: default_paymaster_max_gas_per_op(),
            deposit_floor: default_paymaster_deposit_floor(),
            whitelist: Vec::new(),
            allowed_methods: Vec::new(),
            rate_limit_per_minute: default_paymaster_rate_limit_per_minute(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    // Scalar keys first, tables last: TOML emission (and therefore the
    // config.json → config.toml migration writer in `main`) errors with
    // `ValueAfterTable` when a value follows a sub-table. Deserialization
    // is order-independent, so only the Serialize side cares.
    pub network_id: u32,
    pub log_level: String,
    pub data_dir: PathBuf,
    #[serde(default)]
    pub allow_grant_blocks: bool,
    /// SCIP-0002 / BUG-S1-002: accept blocks with a zero `state_root`
    /// (no commitment). `None` resolves to `true` on regtest (network_id 3)
    /// and `false` on mainnet/testnet; `Some(true)` on mainnet/testnet is a
    /// config error.
    #[serde(default)]
    pub allow_zero_state_root: Option<bool>,
    /// Node operating mode (S3-P12: `[node] mode`).
    #[serde(default)]
    pub node: NodeConfig,
    pub network: NetworkConfig,
    pub storage: StorageConfig,
    /// State-history pruning surface (S3-P12, ADR-0025 `[pruning]`).
    /// `archival` is *not* set here — it resolves from `node.mode` in
    /// [`Config::pruning_config`].
    #[serde(default)]
    pub pruning: PruningConfig,
    /// MCP server surface (AI-P02, ADR-0029 `[mcp]`). Table — stays last
    /// (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub mcp: McpConfig,
    /// ACP escrow surface (AI-P03, ADR-0030 `[acp]`). Table — grouped with
    /// the other sub-tables (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub acp: AcpConfig,
    #[serde(default)]
    pub ui: UiConfig,
    /// JSON-RPC HTTP + WS surface (S4-core-P01). Table — stays last
    /// (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub rpc: RpcConfig,
    /// Read-only explorer REST surface (S4-core-P05). Table — stays last
    /// (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub explorer: ExplorerConfig,
    /// Derived-data indexer + GraphQL surface (S4-core-P07). Table — stays
    /// last (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub indexer: IndexerConfig,
    #[serde(default)]
    pub metrics: MetricsConfig,
    /// Threshold-encryption mempool surface (S5-core-P04, ADR-0040
    /// `[mempool]`). Table — grouped with the trailing sub-tables.
    #[serde(default)]
    pub mempool: MempoolConfig,
    /// Wire snapshot bootstrap surface (S4-res-P01, ADR-0026 Amendment B).
    #[serde(default)]
    pub sync: SyncConfig,
    /// Account abstraction (S5-core-P05, ADR-0041 `[aa]`). Table — last.
    #[serde(default)]
    pub aa: AaConfig,
    /// Paymaster / sponsorship surface (S5-core-P06, ADR-0032 `[paymaster]`).
    /// Table — last (TOML `ValueAfterTable` rule above).
    #[serde(default)]
    pub paymaster: PaymasterConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub listen_addr: SocketAddr,
    pub seeds: Vec<SocketAddr>,
    pub max_peers: usize,
    /// S2-P12 (`peer_ban_threshold`): peer score below which a peer is
    /// temp-banned for 1 h (ADR-0022; mirror of
    /// `strangecoin_net::peer::DEFAULT_BAN_THRESHOLD`). Kept as the
    /// historical S2-P12 key for the temp-ban threshold — the rest of the
    /// S2-P17 scoring surface lives under `peer_scoring_*`.
    #[serde(default = "default_peer_ban_threshold")]
    pub peer_ban_threshold: f32,
    /// S2-P12 (`max_connections`): total concurrent TCP connections managed
    /// by the peer manager (distinct from `max_peers`, the known-peer target
    /// size for sync).
    #[serde(default = "default_max_connections")]
    pub max_connections: usize,
    /// S2-P12 (`max_per_ip_range`): Sybil cap per IPv4 /24 or IPv6 /64 range
    /// in the connection pool (threat V-17; mirror of
    /// `strangecoin_net::peer::DEFAULT_MAX_PER_IP_RANGE`).
    #[serde(default = "default_max_per_ip_range")]
    pub max_per_ip_range: usize,
    /// S2-P16 (`rate_limit_ban_threshold`, ADR-0023): violations inside
    /// `rate_limit_ban_window_sec` that trigger the fast-path ban.
    #[serde(default = "default_rate_limit_ban_threshold")]
    pub rate_limit_ban_threshold: u32,
    /// S2-P16 (`rate_limit_ban_window_sec`): rolling violation window.
    #[serde(default = "default_rate_limit_ban_window_sec")]
    pub rate_limit_ban_window_sec: u64,
    /// S2-P16 (`rate_limit_ban_duration_sec`): fast-path ban duration
    /// (ADR-0023 tuning surface — the prompt key list omits it, ADR
    /// requires ban duration to be tunable).
    #[serde(default = "default_rate_limit_ban_duration_sec")]
    pub rate_limit_ban_duration_sec: u64,
    /// S2-P16 (`rate_limit_main_capacity`, ADR-0023): main bucket burst.
    #[serde(default = "default_rate_limit_main_capacity")]
    pub rate_limit_main_capacity: u32,
    /// S2-P16 (`rate_limit_main_refill`): main bucket tokens per second.
    #[serde(default = "default_rate_limit_main_refill")]
    pub rate_limit_main_refill: u32,
    /// S2-P16 (`rate_limit_per_type`): per-message-type sub-bucket specs of
    /// the form `"capacity/window_secs"` (e.g. `"100/10s"` = 100 burst,
    /// 10 tokens/s). `get_headers`/`get_blocks` are the ADR-0023 legacy sync
    /// sub-buckets (Stage 1 carry-over; beyond the prompt's 3-key list).
    #[serde(default)]
    pub rate_limit_per_type: RateLimitPerTypeConfig,
    /// S2-P17 (`peer_scoring_w_latency`, ADR-0022): latency grading weight.
    #[serde(default = "default_ps_w_latency")]
    pub peer_scoring_w_latency: f32,
    /// S2-P17 (`peer_scoring_w_invalid`): invalid blocks/txs penalty weight
    /// (threat V-15).
    #[serde(default = "default_ps_w_invalid")]
    pub peer_scoring_w_invalid: f32,
    /// S2-P17 (`peer_scoring_w_violation`): protocol-violations penalty
    /// weight (rate-limit feed, threat V-17).
    #[serde(default = "default_ps_w_violation")]
    pub peer_scoring_w_violation: f32,
    /// S2-P17 (`peer_scoring_w_uptime`): uptime grading weight.
    #[serde(default = "default_ps_w_uptime")]
    pub peer_scoring_w_uptime: f32,
    /// S2-P17 (`peer_scoring_warn_threshold`): score below which a peer is
    /// warned (stays connected).
    #[serde(default = "default_ps_warn_threshold")]
    pub peer_scoring_warn_threshold: f32,
    /// S2-P17 (`peer_scoring_persistent_threshold`): score below which a
    /// peer is persistently banned 30 d (`network.json`).
    #[serde(default = "default_ps_persistent_threshold")]
    pub peer_scoring_persistent_threshold: f32,
    /// S2-P17 (`peer_scoring_temp_ban_duration_sec`): temp-ban duration.
    #[serde(default = "default_ps_temp_ban_duration_sec")]
    pub peer_scoring_temp_ban_duration_sec: u64,
    /// S2-P17 (`peer_scoring_persistent_ban_duration_sec`): persistent-ban
    /// duration (ADR-0022: 30 days).
    #[serde(default = "default_ps_persistent_ban_duration_sec")]
    pub peer_scoring_persistent_ban_duration_sec: u64,
    /// S2-P17 (`peer_scoring_invalid_full_weight`): invalid events at which
    /// the penalty reaches `peer_scoring_w_invalid` (ADR-0022
    /// `INVALID_FULL_WEIGHT`).
    #[serde(default = "default_ps_invalid_full_weight")]
    pub peer_scoring_invalid_full_weight: u32,
    /// S2-P17 (`peer_scoring_violation_full_weight`): violations at which
    /// the penalty reaches `peer_scoring_w_violation` (ADR-0022
    /// `VIOLATION_FULL_WEIGHT`).
    #[serde(default = "default_ps_violation_full_weight")]
    pub peer_scoring_violation_full_weight: u32,
}

fn default_peer_ban_threshold() -> f32 {
    0.2
}

fn default_max_connections() -> usize {
    50
}

fn default_max_per_ip_range() -> usize {
    8
}

fn default_rate_limit_ban_threshold() -> u32 {
    5
}

fn default_rate_limit_ban_window_sec() -> u64 {
    60
}

fn default_rate_limit_ban_duration_sec() -> u64 {
    300
}

fn default_rate_limit_main_capacity() -> u32 {
    1000
}

fn default_rate_limit_main_refill() -> u32 {
    100
}

/// Per-type sub-bucket specs (`config.toml: rate_limit_per_type`), values in
/// the `"capacity/window_secs"` format parsed by
/// `strangecoin_net::rate_limiter::parse_rate_spec`. Every field falls back
/// to the ADR-0023 initial table when the key (or the whole table) is absent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RateLimitPerTypeConfig {
    /// `INV` — ADR-0023: 100 burst / 10 per s.
    #[serde(default = "default_rl_inv")]
    pub inv: String,
    /// `BLOCK` — ADR-0023: 30 burst / 3 per s.
    #[serde(default = "default_rl_block")]
    pub block: String,
    /// `TX` — ADR-0023: 1000 burst / 100 per s.
    #[serde(default = "default_rl_tx")]
    pub tx: String,
    /// Legacy `GET_HEADERS` sync sub-bucket (ADR-0023 Stage 1 carry-over).
    #[serde(default = "default_rl_get_headers")]
    pub get_headers: String,
    /// Legacy `GET_BLOCKS` sync sub-bucket (ADR-0023 Stage 1 carry-over).
    #[serde(default = "default_rl_get_blocks")]
    pub get_blocks: String,
    /// `ACP_NEGOTIATE` sub-bucket (AI-P03, ADR-0030 spec §7: 100/10s) —
    /// V-44 ACP spam surfacing.
    #[serde(default = "default_rl_acp_negotiate")]
    pub acp_negotiate: String,
    /// `ACP_TASK` sub-bucket (spec §7: 20/2s).
    #[serde(default = "default_rl_acp_task")]
    pub acp_task: String,
    /// `ACP_SETTLE` sub-bucket (spec §7: 20/2s).
    #[serde(default = "default_rl_acp_settle")]
    pub acp_settle: String,
    /// `ACP_REVOKE` sub-bucket (spec §7: 10/1s).
    #[serde(default = "default_rl_acp_revoke")]
    pub acp_revoke: String,
    /// `ACP_RELAY` sub-bucket (S5-acp-P01, ADR-0034 §7: 100/10s).
    #[serde(default = "default_rl_acp_relay")]
    pub acp_relay: String,
    #[serde(default = "default_rl_get_snapshot")]
    pub get_snapshot: String,
    #[serde(default = "default_rl_snapshot_chunk")]
    pub snapshot_chunk: String,
    /// `GET_WITNESS` sub-bucket (S4-res-P02, ADR-0024 Amendment D).
    #[serde(default = "default_rl_get_witness")]
    pub get_witness: String,
    /// `WITNESS` sub-bucket (S4-res-P02).
    #[serde(default = "default_rl_witness")]
    pub witness: String,
    /// `SEALED_TX` sub-bucket (S5-core-P04, ADR-0040 §5: separate bucket so
    /// sealed-envelope spam never displaces plain transaction traffic).
    #[serde(default = "default_rl_encrypted_tx")]
    pub encrypted_tx: String,
}

fn default_rl_inv() -> String {
    "100/10s".into()
}

fn default_rl_block() -> String {
    "30/10s".into()
}

fn default_rl_tx() -> String {
    "1000/10s".into()
}

fn default_rl_get_headers() -> String {
    "100/10s".into()
}

fn default_rl_get_blocks() -> String {
    "100/10s".into()
}

fn default_rl_acp_negotiate() -> String {
    "100/10s".into()
}

fn default_rl_acp_task() -> String {
    // capacity 20 / window 10 s ⇒ refill 2/s (spec §7 `task_refill = 2`).
    "20/10s".into()
}

fn default_rl_acp_settle() -> String {
    // capacity 20 / window 10 s ⇒ refill 2/s (spec §7 `settle_refill = 2`).
    "20/10s".into()
}

fn default_rl_acp_revoke() -> String {
    // capacity 10 / window 10 s ⇒ refill 1/s (spec §7 `revoke_refill = 1`).
    "10/10s".into()
}

fn default_rl_acp_relay() -> String {
    "100/10s".into()
}

fn default_rl_get_snapshot() -> String {
    "100/10s".into()
}

fn default_rl_snapshot_chunk() -> String {
    "2000/10s".into()
}

fn default_rl_get_witness() -> String {
    "100/10s".into()
}

fn default_rl_witness() -> String {
    "200/10s".into()
}

fn default_rl_encrypted_tx() -> String {
    "1000/10s".into()
}

// S2-P17 peer-scoring defaults — mirrors of strangecoin_net::peer::scoring
// (ADR-0022 initial tables).

fn default_ps_w_latency() -> f32 {
    0.2
}

fn default_ps_w_invalid() -> f32 {
    0.5
}

fn default_ps_w_violation() -> f32 {
    0.2
}

fn default_ps_w_uptime() -> f32 {
    0.1
}

fn default_ps_warn_threshold() -> f32 {
    0.4
}

fn default_ps_persistent_threshold() -> f32 {
    0.05
}

fn default_ps_temp_ban_duration_sec() -> u64 {
    3600
}

fn default_ps_persistent_ban_duration_sec() -> u64 {
    60 * 60 * 24 * 30
}

fn default_ps_invalid_full_weight() -> u32 {
    6
}

fn default_ps_violation_full_weight() -> u32 {
    4
}

impl Default for RateLimitPerTypeConfig {
    fn default() -> Self {
        RateLimitPerTypeConfig {
            inv: default_rl_inv(),
            block: default_rl_block(),
            tx: default_rl_tx(),
            get_headers: default_rl_get_headers(),
            get_blocks: default_rl_get_blocks(),
            acp_negotiate: default_rl_acp_negotiate(),
            acp_task: default_rl_acp_task(),
            acp_settle: default_rl_acp_settle(),
            acp_revoke: default_rl_acp_revoke(),
            acp_relay: default_rl_acp_relay(),
            get_snapshot: default_rl_get_snapshot(),
            snapshot_chunk: default_rl_snapshot_chunk(),
            get_witness: default_rl_get_witness(),
            witness: default_rl_witness(),
            encrypted_tx: default_rl_encrypted_tx(),
        }
    }
}

impl Default for NetworkConfig {
    fn default() -> Self {
        NetworkConfig {
            listen_addr: "127.0.0.1:8081".parse().unwrap(),
            seeds: vec![],
            max_peers: 50,
            peer_ban_threshold: default_peer_ban_threshold(),
            max_connections: default_max_connections(),
            max_per_ip_range: default_max_per_ip_range(),
            rate_limit_ban_threshold: default_rate_limit_ban_threshold(),
            rate_limit_ban_window_sec: default_rate_limit_ban_window_sec(),
            rate_limit_ban_duration_sec: default_rate_limit_ban_duration_sec(),
            rate_limit_main_capacity: default_rate_limit_main_capacity(),
            rate_limit_main_refill: default_rate_limit_main_refill(),
            rate_limit_per_type: RateLimitPerTypeConfig::default(),
            peer_scoring_w_latency: default_ps_w_latency(),
            peer_scoring_w_invalid: default_ps_w_invalid(),
            peer_scoring_w_violation: default_ps_w_violation(),
            peer_scoring_w_uptime: default_ps_w_uptime(),
            peer_scoring_warn_threshold: default_ps_warn_threshold(),
            peer_scoring_persistent_threshold: default_ps_persistent_threshold(),
            peer_scoring_temp_ban_duration_sec: default_ps_temp_ban_duration_sec(),
            peer_scoring_persistent_ban_duration_sec: default_ps_persistent_ban_duration_sec(),
            peer_scoring_invalid_full_weight: default_ps_invalid_full_weight(),
            peer_scoring_violation_full_weight: default_ps_violation_full_weight(),
        }
    }
}

/// Backend directory of the single RocksDB engine (ADR-0024 §Decision
/// "Config surface").
///
/// S3-P08 removed the `storage.engine` key: `"rocksdb"` was the only
/// value left after the transitional `"leveldb"` backend died with the
/// one-shot LevelDB → RocksDB migration, and a single-choice key is dead
/// weight. A leftover `engine = ...` line in an old `config.toml` is
/// ignored with a warning at [`Config::load`] — the historical
/// `<exe_dir>/blockchain_db_{port}` directory it used to point at is refused
/// on open (S4-res-P04); convert it with v3.0.x tooling before upgrading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageConfig {
    /// Backend directory (default `./data/rocksdb`). Relative paths
    /// resolve against the process CWD.
    #[serde(default = "default_storage_path")]
    pub path: PathBuf,

    /// LRU entry budget for the block/tx read cache (S3-P10, prompt
    /// task 4). Default 4096; `0` disables the cache (raw engine, no
    /// `CachedEngine` wrapper). The state CF is never cached here — the
    /// monolith `StateCache` holds the full current state in RAM.
    #[serde(default = "default_block_cache_capacity")]
    pub block_cache_capacity: usize,
}

fn default_storage_path() -> PathBuf {
    "./data/rocksdb".into()
}

/// S3-P10: default block/tx LRU capacity (prompt task 3: 4096).
fn default_block_cache_capacity() -> usize {
    4096
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            path: default_storage_path(),
            block_cache_capacity: default_block_cache_capacity(),
        }
    }
}

/// S3-P08: detect a leftover `engine = ...` line in raw `config.toml`
/// text. The key left the schema (serde ignores it), so the warning is
/// the only trace an old config leaves behind; comment lines never match.
fn removed_storage_engine_key(content: &str) -> bool {
    content.lines().map(str::trim_start).any(|line| {
        line.strip_prefix("engine")
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .is_some()
    })
}

/// S3-P12: detect a leftover top-level `node_mode = ...` line in raw
/// `config.toml` text — the key moved into the `[node]` table as `mode`
/// (ADR-0025 config surface). Same raw-text approach (and same
/// comment-line immunity) as [`removed_storage_engine_key`]; a key that
/// merely *starts* with `node_mode` (`node_mode_x = 1`) never matches
/// because `=` must follow immediately.
fn removed_node_mode_key(content: &str) -> bool {
    content.lines().map(str::trim_start).any(|line| {
        line.strip_prefix("node_mode")
            .and_then(|rest| rest.trim_start().strip_prefix('='))
            .is_some()
    })
}

impl Config {
    pub fn load(path: &std::path::Path) -> Result<Self, StrangecoinError> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| StrangecoinError::ConfigError(format!("Failed to read config: {}", e)))?;
        if removed_storage_engine_key(&content) {
            tracing::warn!(
                "the `storage.engine` config key was removed in Stage 3 (S3-P08): opening \
                 RocksDB at `storage.path`; a legacy \
                 <exe_dir>/blockchain_db_{{port}} directory is refused on open — convert it \
                 with v3.0.x tooling before upgrading; the stale `engine = ...` line can be \
                 deleted"
            );
        }
        if removed_node_mode_key(&content) {
            tracing::warn!(
                "the top-level `node_mode` config key moved to the `[node]` table in Stage 3 \
                 (S3-P12, ADR-0025): write `mode = \"archival\"` under a `[node]` section \
                 instead; the stale top-level line is ignored (the key had no behavior \
                 before S3-P12, so no setting is lost)"
            );
        }
        let config: Config = toml::from_str(&content)
            .map_err(|e| StrangecoinError::ConfigError(format!("Failed to parse config: {}", e)))?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), StrangecoinError> {
        if self.network_id == 0 {
            return Err(StrangecoinError::ConfigError(
                "network_id must be > 0".into(),
            ));
        }
        if self.network_id != 1 && self.network_id != 2 && self.network_id != 3 {
            return Err(StrangecoinError::ConfigError(format!(
                "network_id must be 1 (mainnet), 2 (testnet), or 3 (regtest), got {}",
                self.network_id
            )));
        }
        if self.allow_zero_state_root == Some(true) && self.network_id != 3 {
            return Err(StrangecoinError::ConfigError(
                "allow_zero_state_root is only permitted on regtest (network_id = 3)".into(),
            ));
        }
        if self.sync.enabled
            && (self.sync.snapshot_peers.is_empty() || self.sync.max_age_blocks == 0)
        {
            return Err(StrangecoinError::ConfigError(
                "[sync] enabled requires non-empty snapshot_peers and max_age_blocks > 0".into(),
            ));
        }
        if self.network.max_peers == 0 {
            return Err(StrangecoinError::ConfigError(
                "max_peers must be > 0".into(),
            ));
        }
        if !(self.network.peer_ban_threshold > 0.0 && self.network.peer_ban_threshold < 1.0) {
            return Err(StrangecoinError::ConfigError(format!(
                "peer_ban_threshold must be in (0, 1), got {}",
                self.network.peer_ban_threshold
            )));
        }
        // S2-P17 (ADR-0022): band ordering 0 < persistent < temp < warn < 1
        // and non-degenerate grading weights.
        let ps = &self.network;
        if !(ps.peer_scoring_persistent_threshold > 0.0
            && ps.peer_scoring_persistent_threshold < ps.peer_ban_threshold
            && ps.peer_ban_threshold < ps.peer_scoring_warn_threshold
            && ps.peer_scoring_warn_threshold < 1.0)
        {
            return Err(StrangecoinError::ConfigError(format!(
                "peer scoring thresholds must satisfy 0 < persistent ({}) < \
                 peer_ban_threshold ({}) < warn ({}) < 1",
                ps.peer_scoring_persistent_threshold,
                ps.peer_ban_threshold,
                ps.peer_scoring_warn_threshold
            )));
        }
        for (name, weight) in [
            ("peer_scoring_w_latency", ps.peer_scoring_w_latency),
            ("peer_scoring_w_invalid", ps.peer_scoring_w_invalid),
            ("peer_scoring_w_violation", ps.peer_scoring_w_violation),
            ("peer_scoring_w_uptime", ps.peer_scoring_w_uptime),
        ] {
            if !(weight.is_finite() && weight >= 0.0) {
                return Err(StrangecoinError::ConfigError(format!(
                    "{name} must be a finite value >= 0, got {weight}"
                )));
            }
        }
        if ps.peer_scoring_w_latency + ps.peer_scoring_w_uptime <= 0.0 {
            return Err(StrangecoinError::ConfigError(
                "peer_scoring_w_latency + peer_scoring_w_uptime must be > 0 \
                 (grading part of the score)"
                    .into(),
            ));
        }
        if ps.peer_scoring_temp_ban_duration_sec == 0 {
            return Err(StrangecoinError::ConfigError(
                "peer_scoring_temp_ban_duration_sec must be > 0".into(),
            ));
        }
        if ps.peer_scoring_persistent_ban_duration_sec == 0 {
            return Err(StrangecoinError::ConfigError(
                "peer_scoring_persistent_ban_duration_sec must be > 0".into(),
            ));
        }
        if ps.peer_scoring_invalid_full_weight == 0 {
            return Err(StrangecoinError::ConfigError(
                "peer_scoring_invalid_full_weight must be > 0".into(),
            ));
        }
        if ps.peer_scoring_violation_full_weight == 0 {
            return Err(StrangecoinError::ConfigError(
                "peer_scoring_violation_full_weight must be > 0".into(),
            ));
        }
        if self.network.max_connections == 0 {
            return Err(StrangecoinError::ConfigError(
                "max_connections must be > 0".into(),
            ));
        }
        if self.network.max_per_ip_range == 0 {
            return Err(StrangecoinError::ConfigError(
                "max_per_ip_range must be > 0".into(),
            ));
        }
        if self.network.rate_limit_ban_threshold == 0 {
            return Err(StrangecoinError::ConfigError(
                "rate_limit_ban_threshold must be > 0".into(),
            ));
        }
        if self.network.rate_limit_ban_window_sec == 0 {
            return Err(StrangecoinError::ConfigError(
                "rate_limit_ban_window_sec must be > 0".into(),
            ));
        }
        if self.network.rate_limit_ban_duration_sec == 0 {
            return Err(StrangecoinError::ConfigError(
                "rate_limit_ban_duration_sec must be > 0".into(),
            ));
        }
        if self.network.rate_limit_main_capacity == 0 {
            return Err(StrangecoinError::ConfigError(
                "rate_limit_main_capacity must be > 0".into(),
            ));
        }
        if self.network.rate_limit_main_refill == 0 {
            return Err(StrangecoinError::ConfigError(
                "rate_limit_main_refill must be > 0".into(),
            ));
        }
        // Spec parsing lives in strangecoin-net (feature `net`, mandatory on
        // Stage 2 — same gate as `peer_manager_config`).
        #[cfg(feature = "net")]
        {
            let pt = &self.network.rate_limit_per_type;
            for (name, spec) in [
                ("inv", &pt.inv),
                ("block", &pt.block),
                ("tx", &pt.tx),
                ("get_headers", &pt.get_headers),
                ("get_blocks", &pt.get_blocks),
                // AI-P03 (ADR-0030 spec §7) — `net` implies `net/acp`, so
                // the ACP tunables always exist on this path.
                ("acp_negotiate", &pt.acp_negotiate),
                ("acp_task", &pt.acp_task),
                ("acp_settle", &pt.acp_settle),
                ("acp_revoke", &pt.acp_revoke),
                ("acp_relay", &pt.acp_relay),
                ("get_snapshot", &pt.get_snapshot),
                ("snapshot_chunk", &pt.snapshot_chunk),
                ("get_witness", &pt.get_witness),
                ("witness", &pt.witness),
                ("encrypted_tx", &pt.encrypted_tx),
            ] {
                if let Err(err) = strangecoin_net::rate_limiter::parse_rate_spec(spec) {
                    return Err(StrangecoinError::ConfigError(format!(
                        "rate_limit_per_type.{name}: {err}"
                    )));
                }
            }
        }
        // S5-core-P04 (ADR-0040): the v1 threshold-encryption mempool uses a
        // trusted key holder; mainnet stays fail-closed until DKG/SCIP-5
        // activation. Testnet/regtest may opt in (activation is still gated
        // by the consensus registry at `consensus_version >= 4`).
        if self.mempool.encrypted_mode
            && self.network_id == strangecoin_core::consensus::CHAIN_ID_MAINNET
        {
            return Err(StrangecoinError::ConfigError(
                "mempool.encrypted_mode is not available on mainnet (trusted key holder v1; ADR-0040)"
                    .into(),
            ));
        }
        // S5-core-P06 (ADR-0032): `[paymaster]` fail-closed surface. The
        // deposit floor can never sit below the consensus floor (checked
        // unconditionally), and an enabled paymaster must have usable
        // quota/gas budgets — a zero would silently deny every sponsor op.
        if self.paymaster.deposit_floor < strangecoin_core::aa::PAYMASTER_DEPOSIT_FLOOR {
            return Err(StrangecoinError::ConfigError(format!(
                "paymaster.deposit_floor must be >= {} (core consensus floor), got {}",
                strangecoin_core::aa::PAYMASTER_DEPOSIT_FLOOR,
                self.paymaster.deposit_floor
            )));
        }
        if self.paymaster.enabled
            && (self.paymaster.quota_window_blocks == 0
                || self.paymaster.per_agent_quota == 0
                || self.paymaster.max_gas_per_op == 0)
        {
            return Err(StrangecoinError::ConfigError(
                "[paymaster] enabled requires quota_window_blocks, per_agent_quota and max_gas_per_op > 0"
                    .into(),
            ));
        }
        if self.data_dir.as_os_str().is_empty() {
            return Err(StrangecoinError::ConfigError(
                "data_dir must not be empty".into(),
            ));
        }
        if self.storage.path.as_os_str().is_empty() {
            return Err(StrangecoinError::ConfigError(
                "storage.path must not be empty".into(),
            ));
        }
        // AI-P02 (ADR-0029): `[mcp]` surface sanity — a typo'd transport or
        // unparseable bind address must fail at load, not at listener start.
        if !matches!(self.mcp.transport.as_str(), "stdio" | "http-sse" | "both") {
            return Err(StrangecoinError::ConfigError(format!(
                "mcp.transport must be one of \"stdio\" | \"http-sse\" | \"both\", got {:?}",
                self.mcp.transport
            )));
        }
        if self.mcp.enabled && self.mcp.http_listen.parse::<SocketAddr>().is_err() {
            return Err(StrangecoinError::ConfigError(format!(
                "mcp.http_listen must be a socket address (ip:port), got {:?}",
                self.mcp.http_listen
            )));
        }
        if !(1..=4096).contains(&self.mcp.max_page) {
            return Err(StrangecoinError::ConfigError(format!(
                "mcp.max_page must be in 1..=4096, got {}",
                self.mcp.max_page
            )));
        }
        // S4-core-P01: `[rpc]` sanity — fail at config load, not at bind.
        if self.rpc.http_port == 0 || self.rpc.ws_port == 0 {
            return Err(StrangecoinError::ConfigError(
                "rpc.http_port and rpc.ws_port must be non-zero".into(),
            ));
        }
        if self.rpc.http_port == self.rpc.ws_port {
            return Err(StrangecoinError::ConfigError(
                "rpc.http_port and rpc.ws_port must differ".into(),
            ));
        }
        if self.rpc.max_connections == 0 || self.rpc.request_timeout_ms == 0 {
            return Err(StrangecoinError::ConfigError(
                "rpc.max_connections and rpc.request_timeout_ms must be non-zero".into(),
            ));
        }
        if self.rpc.requests_per_minute == 0 {
            return Err(StrangecoinError::ConfigError(
                "rpc.requests_per_minute must be non-zero".into(),
            ));
        }
        // AI-P06: signer mode is a closed enum; height TTL must be positive.
        if !matches!(self.rpc.agent_signer.as_str(), "none" | "node_seed") {
            return Err(StrangecoinError::ConfigError(format!(
                "rpc.agent_signer must be one of \"none\" | \"node_seed\", got {:?}",
                self.rpc.agent_signer
            )));
        }
        if self.rpc.agent_ttl_blocks == 0 {
            return Err(StrangecoinError::ConfigError(
                "rpc.agent_ttl_blocks must be non-zero".into(),
            ));
        }
        // S4-core-P05: `[explorer]` sanity — fail at config load, not bind.
        if self.explorer.http_port == 0 {
            return Err(StrangecoinError::ConfigError(
                "explorer.http_port must be non-zero".into(),
            ));
        }
        if self.explorer.http_port == self.rpc.http_port
            || self.explorer.http_port == self.rpc.ws_port
        {
            return Err(StrangecoinError::ConfigError(
                "explorer.http_port must differ from rpc.http_port and rpc.ws_port".into(),
            ));
        }
        if self.explorer.requests_per_minute == 0 {
            return Err(StrangecoinError::ConfigError(
                "explorer.requests_per_minute must be non-zero".into(),
            ));
        }
        if self.explorer.max_limit == 0 || self.explorer.max_limit > 100 {
            return Err(StrangecoinError::ConfigError(
                "explorer.max_limit must be in 1..=100".into(),
            ));
        }
        if self.explorer.scan_blocks == 0 {
            return Err(StrangecoinError::ConfigError(
                "explorer.scan_blocks must be non-zero".into(),
            ));
        }
        if self.explorer.call_timeout_ms == 0 {
            return Err(StrangecoinError::ConfigError(
                "explorer.call_timeout_ms must be non-zero".into(),
            ));
        }
        // S4-core-P07: `[indexer]` sanity — fail before opening a second DB.
        if self.indexer.http_port == 0
            || self.indexer.http_port == self.rpc.http_port
            || self.indexer.http_port == self.rpc.ws_port
            || self.indexer.http_port == self.explorer.http_port
        {
            return Err(StrangecoinError::ConfigError(
                "indexer.http_port must be non-zero and distinct from rpc/explorer ports".into(),
            ));
        }
        if self.indexer.max_page == 0 || self.indexer.max_page > 1000 {
            return Err(StrangecoinError::ConfigError(
                "indexer.max_page must be in 1..=1000".into(),
            ));
        }
        if self.indexer.path == self.storage.path {
            return Err(StrangecoinError::ConfigError(
                "indexer.path must differ from storage.path (separate database)".into(),
            ));
        }
        if self.metrics.port == 0
            || self.metrics.port == self.rpc.http_port
            || self.metrics.port == self.rpc.ws_port
            || self.metrics.port == self.explorer.http_port
            || self.metrics.port == self.indexer.http_port
        {
            return Err(StrangecoinError::ConfigError(
                "metrics.port must be non-zero and distinct from rpc/explorer/indexer ports".into(),
            ));
        }
        if let Some(endpoint) = &self.metrics.otlp_endpoint {
            let valid = (endpoint.starts_with("http://") || endpoint.starts_with("https://"))
                && endpoint.len() > "http://".len()
                && !endpoint.chars().any(char::is_whitespace);
            if !valid {
                return Err(StrangecoinError::ConfigError(
                    "metrics.otlp_endpoint must be an http(s) URL without whitespace".into(),
                ));
            }
        }
        // AI-P06: the agent listener gets its own port; never collide with a
        // listener that may already be bound by this node.
        if self.rpc.agent_port == 0
            || self.rpc.agent_port == self.rpc.http_port
            || self.rpc.agent_port == self.rpc.ws_port
            || self.rpc.agent_port == self.explorer.http_port
            || self.rpc.agent_port == self.indexer.http_port
            || self.rpc.agent_port == self.metrics.port
            || (self.mcp.enabled
                && self
                    .mcp
                    .http_listen
                    .parse::<SocketAddr>()
                    .map(|addr| addr.port() == self.rpc.agent_port)
                    .unwrap_or(false))
        {
            return Err(StrangecoinError::ConfigError(
                "rpc.agent_port must be non-zero and distinct from other listener ports".into(),
            ));
        }
        // AI-P03 (ADR-0030): a configured `[acp] escrow_contract` must be a
        // valid bech32 address on *this* network — a typo'd contract would
        // make every ACP escrow check fail the #24 `Type` comparison
        // against an address no deposit can ever carry.
        if !self.acp.escrow_contract.is_empty() {
            match strangecoin_core::address::decode_address(&self.acp.escrow_contract) {
                Ok((_, address_network)) if address_network == self.network_id => {}
                Ok((_, address_network)) => {
                    return Err(StrangecoinError::ConfigError(format!(
                        "acp.escrow_contract belongs to network {address_network}, node runs {}",
                        self.network_id
                    )));
                }
                Err(err) => {
                    return Err(StrangecoinError::ConfigError(format!(
                        "acp.escrow_contract: {err}"
                    )));
                }
            }
        }
        if !matches!(self.ui.theme.as_str(), "light" | "dark" | "system") {
            return Err(StrangecoinError::ConfigError(format!(
                "ui.theme must be light, dark, or system, got {}",
                self.ui.theme
            )));
        }
        if !matches!(self.ui.locale.as_str(), "en" | "ru" | "zh") {
            return Err(StrangecoinError::ConfigError(format!(
                "ui.locale must be en, ru, or zh, got {}",
                self.ui.locale
            )));
        }
        Ok(())
    }

    /// Network-aware default (SCIP-0002): `None` → `true` on regtest,
    /// `false` on mainnet/testnet. Explicit values always win.
    pub fn zero_state_root_allowed(&self) -> bool {
        self.allow_zero_state_root.unwrap_or(self.network_id == 3)
    }

    /// Effective pruning config (S3-P12, ADR-0025): the `[pruning]`
    /// table with `archival` resolved from `[node] mode` — the storage
    /// crate's sweep takes one struct, so the node-mode crossing lives
    /// here (mirror of `peer_manager_config`/`rate_limit_config`).
    ///
    /// Only `mode = "archival"` bypasses the sweep; `"light"` sweeps
    /// like `"full"` (ADR-0025 defines no light-node pruning semantics).
    pub fn pruning_config(&self) -> PruningConfig {
        let mut cfg = self.pruning;
        cfg.archival = self.node.mode == NodeMode::Archival;
        cfg
    }
}

#[cfg(feature = "net")]
impl Config {
    /// Map the operator's `config.toml` onto the network crate's peer-manager
    /// tunables (S2-P12 connection caps + S2-P17 `peer_scoring_*`).
    ///
    /// The temp-ban threshold keeps the historical S2-P12 key
    /// `peer_ban_threshold`; every other ADR-0022 weight/threshold/duration
    /// is a `peer_scoring_*` key. The identity keypair (Ed25519 + derived
    /// Noise static) and the `network.json` path are supplied at
    /// construction time by the orchestrator wiring (S2-P13/S2-P19).
    pub fn peer_manager_config(&self) -> strangecoin_net::PeerManagerConfig {
        let net = &self.network;
        strangecoin_net::PeerManagerConfig {
            scoring: strangecoin_net::ScoringConfig {
                w_latency: net.peer_scoring_w_latency,
                w_invalid: net.peer_scoring_w_invalid,
                w_violation: net.peer_scoring_w_violation,
                w_uptime: net.peer_scoring_w_uptime,
                warn_threshold: net.peer_scoring_warn_threshold,
                temp_ban_threshold: net.peer_ban_threshold,
                persistent_ban_threshold: net.peer_scoring_persistent_threshold,
                temp_ban_duration: Duration::from_secs(net.peer_scoring_temp_ban_duration_sec),
                persistent_ban_duration: Duration::from_secs(
                    net.peer_scoring_persistent_ban_duration_sec,
                ),
                invalid_full_weight: net.peer_scoring_invalid_full_weight,
                violation_full_weight: net.peer_scoring_violation_full_weight,
            },
            max_connections: net.max_connections,
            max_per_ip_range: net.max_per_ip_range,
            network_id: self.network_id,
            ..strangecoin_net::PeerManagerConfig::default()
        }
    }

    /// Map the operator's `config.toml` `rate_limit_*` keys onto the network
    /// crate's token-bucket tunables (S2-P16 / ADR-0023).
    ///
    /// Numeric keys map 1:1; the `rate_limit_per_type` specs
    /// (`"capacity/window_secs"`) are re-parsed through
    /// `parse_rate_spec` — `validate()` already rejected malformed specs at
    /// load, so a parse failure here falls back to the ADR-0023 default for
    /// that bucket (hand-built configs that skipped `validate`).
    pub fn rate_limit_config(&self) -> strangecoin_net::RateLimitConfig {
        use strangecoin_net::rate_limiter::{parse_rate_spec, BucketSpec, RateLimitConfig};

        let defaults = RateLimitConfig::default();
        let spec = |raw: &str, fallback: BucketSpec| parse_rate_spec(raw).unwrap_or(fallback);
        let pt = &self.network.rate_limit_per_type;

        RateLimitConfig {
            main: BucketSpec::new(
                self.network.rate_limit_main_capacity,
                self.network.rate_limit_main_refill,
            ),
            get_headers: spec(&pt.get_headers, defaults.get_headers),
            get_blocks: spec(&pt.get_blocks, defaults.get_blocks),
            inv: spec(&pt.inv, defaults.inv),
            block: spec(&pt.block, defaults.block),
            tx: spec(&pt.tx, defaults.tx),
            // AI-P03 (ADR-0030 spec §7): ACP sub-buckets — the root `net`
            // feature always enables `strangecoin-net/acp`, so the fields
            // are unconditionally present on this path.
            acp_negotiate: spec(&pt.acp_negotiate, defaults.acp_negotiate),
            acp_task: spec(&pt.acp_task, defaults.acp_task),
            acp_settle: spec(&pt.acp_settle, defaults.acp_settle),
            acp_revoke: spec(&pt.acp_revoke, defaults.acp_revoke),
            acp_relay: spec(&pt.acp_relay, defaults.acp_relay),
            get_snapshot: spec(&pt.get_snapshot, defaults.get_snapshot),
            snapshot_chunk: spec(&pt.snapshot_chunk, defaults.snapshot_chunk),
            get_witness: spec(&pt.get_witness, defaults.get_witness),
            witness: spec(&pt.witness, defaults.witness),
            encrypted_tx: spec(&pt.encrypted_tx, defaults.encrypted_tx),
            ban_threshold: self.network.rate_limit_ban_threshold,
            ban_window: Duration::from_secs(self.network.rate_limit_ban_window_sec),
            ban_duration: Duration::from_secs(self.network.rate_limit_ban_duration_sec),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            network_id: 3,
            node: NodeConfig::default(),
            network: NetworkConfig::default(),
            storage: StorageConfig::default(),
            pruning: PruningConfig::default(),
            mcp: McpConfig::default(),
            acp: AcpConfig::default(),
            ui: UiConfig::default(),
            rpc: RpcConfig::default(),
            explorer: ExplorerConfig::default(),
            indexer: IndexerConfig::default(),
            metrics: MetricsConfig::default(),
            mempool: MempoolConfig::default(),
            sync: SyncConfig::default(),
            aa: AaConfig::default(),
            paymaster: PaymasterConfig::default(),
            log_level: "info".into(),
            data_dir: "./data".into(),
            allow_grant_blocks: false,
            allow_zero_state_root: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_state_root_default_is_network_aware() {
        let regtest = Config::default();
        assert_eq!(regtest.network_id, 3);
        assert!(regtest.zero_state_root_allowed(), "regtest default is true");

        let mainnet = Config {
            network_id: 1,
            ..Config::default()
        };
        assert!(
            !mainnet.zero_state_root_allowed(),
            "mainnet default is false"
        );

        let testnet = Config {
            network_id: 2,
            ..Config::default()
        };
        assert!(
            !testnet.zero_state_root_allowed(),
            "testnet default is false"
        );
    }

    #[test]
    fn zero_state_root_explicit_value_overrides_default() {
        let strict_regtest = Config {
            allow_zero_state_root: Some(false),
            ..Config::default()
        };
        assert!(!strict_regtest.zero_state_root_allowed());

        let explicit_testnet = Config {
            network_id: 2,
            allow_zero_state_root: Some(true),
            ..Config::default()
        };
        assert!(explicit_testnet.zero_state_root_allowed());
    }

    #[test]
    fn zero_state_root_rejected_on_mainnet_and_testnet() {
        for network_id in [1u32, 2u32] {
            let cfg = Config {
                network_id,
                allow_zero_state_root: Some(true),
                ..Config::default()
            };
            let err = cfg.validate().expect_err("must reject on public networks");
            assert!(err.to_string().contains("allow_zero_state_root"), "{err:?}");
        }
    }

    #[test]
    fn zero_state_root_accepted_on_regtest() {
        let cfg = Config {
            network_id: 3,
            allow_zero_state_root: Some(true),
            ..Config::default()
        };
        cfg.validate().expect("regtest may enable the opt-in");
    }

    // --------------------------------------------------- storage (S3-P07/P08)

    #[test]
    fn storage_defaults_to_rocksdb_at_data_rocksdb() {
        let cfg = Config::default();
        assert_eq!(cfg.storage.path, PathBuf::from("./data/rocksdb"));
        assert_eq!(
            cfg.storage.block_cache_capacity, 4096,
            "S3-P10 default block/tx LRU capacity"
        );
        cfg.validate().expect("default storage config is valid");
    }

    #[test]
    fn storage_block_cache_capacity_parses_and_zero_is_valid() {
        // Explicit capacity (including the off-switch 0) must parse from
        // `[storage]`; a config without the key keeps the 4096 default.
        let with_key = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/rocksdb"
            block_cache_capacity = 128
        "#;
        let cfg: Config = toml::from_str(with_key).expect("capacity key must parse");
        assert_eq!(cfg.storage.block_cache_capacity, 128);
        cfg.validate().expect("128 is valid");

        let zero = with_key.replace("128", "0");
        let cfg0: Config = toml::from_str(&zero).expect("capacity 0 must parse");
        assert_eq!(
            cfg0.storage.block_cache_capacity, 0,
            "0 = cache off switch, must stay valid"
        );
        cfg0.validate().expect("0 is valid");

        // Legacy fixture without the key (S3-P07-era TOML) → default.
        let legacy = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/leveldb"
        "#;
        let cfg_default: Config = toml::from_str(legacy).expect("legacy must parse");
        assert_eq!(cfg_default.storage.block_cache_capacity, 4096);
    }

    #[test]
    fn pre_s3_p07_config_without_engine_key_parses() {
        // The S3-P05-era fixtures (only `path`, still spelled leveldb)
        // must keep parsing: `engine` left the schema entirely in S3-P08 —
        // the operator's data dir migrates itself on open, no key to flip.
        let toml = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/leveldb"
        "#;
        let cfg: Config = toml::from_str(toml).expect("legacy config must parse");
        assert_eq!(cfg.storage.path, PathBuf::from("./data/leveldb"));
        cfg.validate().expect("defaults are valid");
    }

    #[test]
    fn removed_engine_key_is_ignored_and_flagged() {
        // `engine = "leveldb"` (and any other value — `sqlite` included)
        // is no longer part of the schema: old config files keep loading
        // (S3-P08 deviation note: unknown `engine` values are ignored
        // instead of rejected — there is only one backend to mistype now),
        // and `Config::load` warns about the stale line.
        for value in ["leveldb", "rocksdb", "sqlite"] {
            let toml = format!(
                r#"
                network_id = 3
                node = {{ mode = "full" }}
                log_level = "info"
                data_dir = "./data"

                [network]
                listen_addr = "127.0.0.1:8081"
                seeds = []
                max_peers = 50

                [storage]
                path = "./data/rocksdb"
                engine = "{value}"
                "#
            );
            let cfg: Config = toml::from_str(&toml)
                .unwrap_or_else(|err| panic!("engine = {value} must be ignored: {err}"));
            assert_eq!(cfg.storage.path, PathBuf::from("./data/rocksdb"));
            cfg.validate()
                .expect("config with a stale engine key validates");
        }

        // The detector behind the load-time warning: only live
        // `engine = ...` lines count, comments and other keys do not.
        assert!(removed_storage_engine_key("engine = \"leveldb\""));
        assert!(removed_storage_engine_key("  engine=\"leveldb\""));
        assert!(removed_storage_engine_key("\tengine = 'x'"));
        assert!(!removed_storage_engine_key("# engine = \"leveldb\""));
        assert!(!removed_storage_engine_key("network_id = 3"));
        assert!(!removed_storage_engine_key("engineer = 1"));
    }

    #[test]
    fn removed_node_mode_key_detects_only_the_stale_top_level_line() {
        assert!(removed_node_mode_key("node_mode = \"archival\""));
        assert!(removed_node_mode_key("  node_mode=\"full\""));
        assert!(removed_node_mode_key("\tnode_mode = 'x'"));
        // Comments, prefixes and the new spelling never match.
        assert!(!removed_node_mode_key("# node_mode = \"full\""));
        assert!(!removed_node_mode_key("node_mode_extra = 1"));
        assert!(!removed_node_mode_key("mode = \"archival\""));
        assert!(!removed_node_mode_key("network_id = 3"));
    }

    #[test]
    fn pruning_defaults_match_adr0025_when_table_absent() {
        // No `[pruning]` table at all → ADR-0025 initial values.
        let toml = r#"
            network_id = 3
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/rocksdb"
        "#;
        let cfg: Config = toml::from_str(toml).expect("config without [pruning] must parse");
        assert!(cfg.pruning.enabled, "ADR-0025: pruning on by default");
        assert_eq!(cfg.pruning.retention_blocks, 5000, "ADR-0025 default");
        assert_eq!(cfg.pruning.sweep_every_blocks, 100, "ADR-0025 default");
        let effective = cfg.pruning_config();
        assert!(!effective.archival, "mode defaults to full");
        cfg.validate().expect("defaults are valid");
    }

    #[test]
    fn pruning_section_parses_including_partial_tables() {
        let full = r#"
            network_id = 3
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/rocksdb"

            [pruning]
            enabled = true
            retention_blocks = 100
            sweep_every_blocks = 25
        "#;
        let cfg: Config = toml::from_str(full).expect("[pruning] must parse");
        assert!(cfg.pruning.enabled);
        assert_eq!(cfg.pruning.retention_blocks, 100);
        assert_eq!(cfg.pruning.sweep_every_blocks, 25);

        // Partial table: only the keys the operator sets; the rest keep
        // the ADR-0025 per-field defaults.
        let partial = full.replace("enabled = true\n            retention_blocks = 100\n            sweep_every_blocks = 25", "enabled = false");
        let cfg_partial: Config = toml::from_str(&partial).expect("partial [pruning] must parse");
        assert!(!cfg_partial.pruning.enabled);
        assert_eq!(cfg_partial.pruning.retention_blocks, 5000);
        assert_eq!(cfg_partial.pruning.sweep_every_blocks, 100);

        // The emitted `[pruning]` table never carries the mode-derived
        // `archival` flag (serde skip — the mode lives in `[node]`).
        // Serialized on its own: whole-`Config` emission trips a
        // pre-existing `ValueAfterTable` in `NetworkConfig` (S2-P17 put
        // `peer_scoring_*` scalars after the `rate_limit_per_type`
        // table — migration-writer concern, out of S3-P12 scope).
        let serialized = toml::to_string(&cfg.pruning).expect("pruning table serializes");
        assert!(!serialized.contains("archival"), "archival is mode-derived");
        assert!(serialized.contains("retention_blocks"));
    }

    #[test]
    fn pruning_config_resolves_archival_from_node_mode() {
        let parse = |toml: &str| -> Config { toml::from_str(toml).expect("config must parse") };
        let base = r#"
            network_id = 3
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/rocksdb"
        "#;

        // Archival: sweep bypassed.
        let archival = parse(&format!("{base}\n[node]\nmode = \"archival\"\n"));
        assert_eq!(archival.node.mode, NodeMode::Archival);
        assert!(
            archival.pruning_config().archival,
            "archival bypasses sweep"
        );

        // Full: sweeps normally.
        let full = parse(&format!("{base}\n[node]\nmode = \"full\"\n"));
        assert_eq!(full.node.mode, NodeMode::Full);
        assert!(!full.pruning_config().archival);

        // Light sweeps like full (ADR-0025 defines no light semantics).
        let light = parse(&format!("{base}\n[node]\nmode = \"light\"\n"));
        assert_eq!(light.node.mode, NodeMode::Light);
        assert!(!light.pruning_config().archival);

        // Absent `[node]` table → full default.
        let absent = parse(base);
        assert_eq!(absent.node.mode, NodeMode::Full);
        assert!(!absent.pruning_config().archival);
    }

    #[test]
    fn peer_tunables_default_when_missing_from_config_file() {
        // Stage 1.5-era files (no peer keys) must keep parsing — S2-P12
        // serde defaults.
        let toml = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/leveldb"
        "#;
        let cfg: Config = toml::from_str(toml).expect("legacy config must parse");
        assert_eq!(cfg.network.peer_ban_threshold, 0.2);
        assert_eq!(cfg.network.max_connections, 50);
        assert_eq!(cfg.network.max_per_ip_range, 8);
        cfg.validate().expect("defaults are valid");
    }

    #[test]
    fn peer_tunables_reject_invalid_values() {
        let base = Config::default();
        let bad_threshold = Config {
            network: NetworkConfig {
                peer_ban_threshold: 1.5,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(bad_threshold.validate().is_err());

        let bad_connections = Config {
            network: NetworkConfig {
                max_connections: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(bad_connections.validate().is_err());

        let bad_per_ip = Config {
            network: NetworkConfig {
                max_per_ip_range: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(bad_per_ip.validate().is_err());
    }

    #[cfg(feature = "net")]
    #[test]
    fn peer_manager_config_maps_file_tunables() {
        let cfg = Config {
            network: NetworkConfig {
                peer_ban_threshold: 0.35,
                max_connections: 12,
                max_per_ip_range: 3,
                ..Config::default().network
            },
            ..Config::default()
        };
        cfg.validate().expect("tunables are valid");
        let pm = cfg.peer_manager_config();
        assert_eq!(pm.scoring.temp_ban_threshold, 0.35);
        assert_eq!(pm.max_connections, 12);
        assert_eq!(pm.max_per_ip_range, 3);
        assert_eq!(pm.network_id, 3);
        assert_eq!(pm.scoring.warn_threshold, 0.4, "ADR-0022 default");
        assert_eq!(pm.scoring.persistent_ban_threshold, 0.05);
        assert!(
            pm.network_json_path.is_none(),
            "path is supplied at wiring time, not from config.toml"
        );
    }

    #[test]
    fn peer_scoring_tunables_default_when_missing_from_config_file() {
        // Pre-S2-P17 files (no peer_scoring_* keys) must keep parsing and
        // get the ADR-0022 initial tables — S2-P17 serde defaults.
        let toml = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/leveldb"
        "#;
        let cfg: Config = toml::from_str(toml).expect("legacy config must parse");
        assert_eq!(cfg.network.peer_scoring_w_latency, 0.2);
        assert_eq!(cfg.network.peer_scoring_w_invalid, 0.5);
        assert_eq!(cfg.network.peer_scoring_w_violation, 0.2);
        assert_eq!(cfg.network.peer_scoring_w_uptime, 0.1);
        assert_eq!(cfg.network.peer_scoring_warn_threshold, 0.4);
        assert_eq!(cfg.network.peer_scoring_persistent_threshold, 0.05);
        assert_eq!(cfg.network.peer_scoring_temp_ban_duration_sec, 3600);
        assert_eq!(
            cfg.network.peer_scoring_persistent_ban_duration_sec,
            60 * 60 * 24 * 30
        );
        assert_eq!(cfg.network.peer_scoring_invalid_full_weight, 6);
        assert_eq!(cfg.network.peer_scoring_violation_full_weight, 4);
        cfg.validate().expect("defaults are valid");
    }

    #[cfg(feature = "net")]
    #[test]
    fn peer_scoring_config_defaults_match_adr0022() {
        let pm = Config::default().peer_manager_config();
        let dflt = strangecoin_net::ScoringConfig::default();
        assert_eq!(pm.scoring, dflt);
    }

    #[test]
    fn peer_scoring_tunables_reject_invalid_values() {
        let base = Config::default();

        let inverted_bands = Config {
            network: NetworkConfig {
                peer_scoring_warn_threshold: 0.1,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(inverted_bands.validate().is_err());

        let negative_weight = Config {
            network: NetworkConfig {
                peer_scoring_w_invalid: -0.1,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(negative_weight.validate().is_err());

        let zero_grading = Config {
            network: NetworkConfig {
                peer_scoring_w_latency: 0.0,
                peer_scoring_w_uptime: 0.0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_grading.validate().is_err());

        let zero_full_weight = Config {
            network: NetworkConfig {
                peer_scoring_invalid_full_weight: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_full_weight.validate().is_err());

        let zero_duration = Config {
            network: NetworkConfig {
                peer_scoring_temp_ban_duration_sec: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_duration.validate().is_err());
    }

    #[cfg(feature = "net")]
    #[test]
    fn peer_scoring_maps_file_tunables() {
        let cfg = Config {
            network: NetworkConfig {
                peer_ban_threshold: 0.25,
                peer_scoring_w_latency: 0.3,
                peer_scoring_w_invalid: 0.4,
                peer_scoring_w_violation: 0.2,
                peer_scoring_w_uptime: 0.1,
                peer_scoring_warn_threshold: 0.6,
                peer_scoring_persistent_threshold: 0.08,
                peer_scoring_temp_ban_duration_sec: 1800,
                peer_scoring_persistent_ban_duration_sec: 86_400,
                peer_scoring_invalid_full_weight: 9,
                peer_scoring_violation_full_weight: 5,
                ..Config::default().network
            },
            ..Config::default()
        };
        cfg.validate().expect("tunables are valid");
        let pm = cfg.peer_manager_config();
        assert_eq!(pm.scoring.temp_ban_threshold, 0.25);
        assert_eq!(pm.scoring.w_latency, 0.3);
        assert_eq!(pm.scoring.w_invalid, 0.4);
        assert_eq!(pm.scoring.w_violation, 0.2);
        assert_eq!(pm.scoring.w_uptime, 0.1);
        assert_eq!(pm.scoring.warn_threshold, 0.6);
        assert_eq!(pm.scoring.persistent_ban_threshold, 0.08);
        assert_eq!(pm.scoring.temp_ban_duration, Duration::from_secs(1800));
        assert_eq!(
            pm.scoring.persistent_ban_duration,
            Duration::from_secs(86_400)
        );
        assert_eq!(pm.scoring.invalid_full_weight, 9);
        assert_eq!(pm.scoring.violation_full_weight, 5);
    }

    #[test]
    fn rate_limit_defaults_when_missing_from_config_file() {
        // Stage 1.5-era files (no rate_limit keys) must keep parsing and get
        // the ADR-0023 initial table — S2-P16 serde defaults.
        let toml = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/leveldb"
        "#;
        let cfg: Config = toml::from_str(toml).expect("legacy config must parse");
        assert_eq!(cfg.network.rate_limit_ban_threshold, 5);
        assert_eq!(cfg.network.rate_limit_ban_window_sec, 60);
        assert_eq!(cfg.network.rate_limit_ban_duration_sec, 300);
        assert_eq!(cfg.network.rate_limit_main_capacity, 1000);
        assert_eq!(cfg.network.rate_limit_main_refill, 100);
        assert_eq!(cfg.network.rate_limit_per_type.inv, "100/10s");
        assert_eq!(cfg.network.rate_limit_per_type.block, "30/10s");
        assert_eq!(cfg.network.rate_limit_per_type.tx, "1000/10s");
        assert_eq!(cfg.network.rate_limit_per_type.get_headers, "100/10s");
        assert_eq!(cfg.network.rate_limit_per_type.get_blocks, "100/10s");
        cfg.validate().expect("defaults are valid");
    }

    #[test]
    fn rate_limit_tunables_reject_invalid_values() {
        let base = Config::default();

        let zero_threshold = Config {
            network: NetworkConfig {
                rate_limit_ban_threshold: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_threshold.validate().is_err());

        let zero_capacity = Config {
            network: NetworkConfig {
                rate_limit_main_capacity: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_capacity.validate().is_err());

        let zero_refill = Config {
            network: NetworkConfig {
                rate_limit_main_refill: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_refill.validate().is_err());

        let zero_window = Config {
            network: NetworkConfig {
                rate_limit_ban_window_sec: 0,
                ..base.network.clone()
            },
            ..Config::default()
        };
        assert!(zero_window.validate().is_err());
    }

    #[cfg(feature = "net")]
    #[test]
    fn rate_limit_per_type_rejects_malformed_specs() {
        let base = Config::default();
        let bad_spec = Config {
            network: NetworkConfig {
                rate_limit_per_type: RateLimitPerTypeConfig {
                    inv: "abc".into(),
                    ..RateLimitPerTypeConfig::default()
                },
                ..base.network.clone()
            },
            ..Config::default()
        };
        let err = bad_spec
            .validate()
            .expect_err("malformed inv spec must be rejected");
        assert!(
            err.to_string().contains("rate_limit_per_type.inv"),
            "error names the offending key: {err}"
        );
    }

    #[cfg(feature = "net")]
    #[test]
    fn rate_limit_config_maps_file_tunables() {
        let cfg = Config {
            network: NetworkConfig {
                rate_limit_ban_threshold: 9,
                rate_limit_ban_window_sec: 30,
                rate_limit_ban_duration_sec: 120,
                rate_limit_main_capacity: 5000,
                rate_limit_main_refill: 50,
                rate_limit_per_type: RateLimitPerTypeConfig {
                    inv: "200/10s".into(),
                    ..RateLimitPerTypeConfig::default()
                },
                ..Config::default().network
            },
            ..Config::default()
        };
        cfg.validate().expect("tunables are valid");
        let rl = cfg.rate_limit_config();
        assert_eq!(rl.main.capacity, 5000);
        assert_eq!(rl.main.refill, 50);
        assert_eq!(rl.ban_threshold, 9);
        assert_eq!(rl.ban_window, Duration::from_secs(30));
        assert_eq!(rl.ban_duration, Duration::from_secs(120));
        assert_eq!(rl.inv.capacity, 200);
        assert_eq!(rl.inv.refill, 20, "200/10s => 20 tokens/s");
        // Untouched keys keep ADR-0023 defaults.
        assert_eq!(rl.block.capacity, 30);
        assert_eq!(rl.block.refill, 3);
        assert_eq!(rl.tx.capacity, 1000);
        assert_eq!(rl.tx.refill, 100);
        assert_eq!(rl.get_headers.capacity, 100);
        assert_eq!(rl.get_blocks.refill, 10);
    }

    #[cfg(feature = "net")]
    #[test]
    fn rate_limit_config_defaults_match_adr0023() {
        let rl = Config::default().rate_limit_config();
        let dflt = strangecoin_net::RateLimitConfig::default();
        assert_eq!(rl, dflt);
    }

    #[cfg(feature = "net")]
    #[test]
    fn snapshot_rate_buckets_map_from_config() {
        let cfg = Config {
            network: NetworkConfig {
                rate_limit_per_type: RateLimitPerTypeConfig {
                    get_snapshot: "20/10s".into(),
                    snapshot_chunk: "400/10s".into(),
                    ..RateLimitPerTypeConfig::default()
                },
                ..Config::default().network
            },
            ..Config::default()
        };
        cfg.validate().expect("snapshot specs are valid");
        let rl = cfg.rate_limit_config();
        assert_eq!(rl.get_snapshot.capacity, 20);
        assert_eq!(rl.get_snapshot.refill, 2);
        assert_eq!(rl.snapshot_chunk.capacity, 400);
        assert_eq!(rl.snapshot_chunk.refill, 40);

        let bad = Config {
            network: NetworkConfig {
                rate_limit_per_type: RateLimitPerTypeConfig {
                    snapshot_chunk: "garbage".into(),
                    ..RateLimitPerTypeConfig::default()
                },
                ..Config::default().network
            },
            ..Config::default()
        };
        assert!(bad.validate().is_err(), "malformed snapshot spec must fail");
    }

    #[test]
    fn sync_config_defaults_parse_and_validate() {
        let defaults = Config::default().sync;
        assert!(!defaults.enabled);
        assert!(defaults.snapshot_peers.is_empty());
        assert_eq!(defaults.max_age_blocks, 1000);

        let raw = r#"
            network_id = 3
            node = { mode = "full" }
            log_level = "info"
            data_dir = "./data"

            [network]
            listen_addr = "127.0.0.1:8081"
            seeds = []
            max_peers = 50

            [storage]
            path = "./data/rocksdb"

            [sync]
            enabled = true
            snapshot_peers = ["127.0.0.1:8082", "127.0.0.1:8083"]
            max_age_blocks = 500
        "#;
        let cfg: Config = toml::from_str(raw).expect("[sync] must parse");
        cfg.validate().expect("valid sync config");
        assert!(cfg.sync.enabled);
        assert_eq!(cfg.sync.snapshot_peers.len(), 2);
        assert_eq!(cfg.sync.max_age_blocks, 500);

        let invalid = Config {
            sync: SyncConfig {
                enabled: true,
                snapshot_peers: Vec::new(),
                max_age_blocks: 500,
                ..SyncConfig::default()
            },
            ..Config::default()
        };
        assert!(invalid.validate().is_err(), "enabled needs snapshot peers");
    }

    #[test]
    fn ui_config_defaults_and_table_parse() {
        let cfg = Config::default();
        assert_eq!(cfg.ui.theme, "system");
        assert_eq!(cfg.ui.locale, "en");

        let with_ui = r#"
network_id = 3
log_level = "info"
data_dir = "./data"
[network]
listen_addr = "127.0.0.1:9333"
seeds = []
max_peers = 8
[storage]
path = "./data/rocksdb"
[ui]
theme = "dark"
locale = "ru"
"#;
        let cfg: Config = toml::from_str(with_ui).expect("[ui] must parse");
        assert_eq!(cfg.ui.theme, "dark");
        assert_eq!(cfg.ui.locale, "ru");
        cfg.validate().expect("valid ui settings must validate");
    }

    #[test]
    fn ui_config_rejects_unknown_theme_and_locale() {
        let mut cfg = Config::default();
        cfg.ui.theme = "neon".into();
        assert!(cfg.validate().is_err());
        cfg.ui.theme = "dark".into();
        cfg.ui.locale = "fr".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn acp_lifecycle_sweep_defaults_and_table_parse() {
        let cfg = Config::default();
        assert_eq!(cfg.acp.lifecycle_sweep_every_blocks, 10);
        assert_eq!(cfg.acp.contract_option(), None);
        let base = "network_id = 3\nlog_level = \"info\"\ndata_dir = \"./data\"\n[network]\nlisten_addr = \"127.0.0.1:8081\"\nseeds = []\nmax_peers = 50\n[storage]\npath = \"./data/rocksdb\"\n";
        let parsed: Config =
            toml::from_str(&format!("{base}[acp]\nlifecycle_sweep_every_blocks = 25\n"))
                .expect("[acp] must parse");
        assert_eq!(parsed.acp.lifecycle_sweep_every_blocks, 25);
        let legacy: Config =
            toml::from_str(&format!("{base}[acp]\nescrow_contract = \"rsc1test\"\n"))
                .expect("legacy [acp] tables without the new key still parse");
        assert_eq!(legacy.acp.lifecycle_sweep_every_blocks, 10);
    }

    #[test]
    fn rpc_config_defaults_and_table_parse() {
        let cfg = Config::default();
        assert!(!cfg.rpc.enabled, "RPC is opt-in");
        assert_eq!(cfg.rpc.http_port, 8545);
        assert_eq!(cfg.rpc.ws_port, 8546);
        assert_eq!(cfg.rpc.max_connections, 100);
        assert_eq!(cfg.rpc.request_timeout_ms, 5_000);
        assert!(!cfg.rpc.agent_enabled);
        assert_eq!(cfg.rpc.agent_port, 9002);
        assert_eq!(cfg.rpc.agent_signer, "none");
        assert_eq!(cfg.rpc.agent_ttl_blocks, 3_600);

        let with_rpc = r#"
network_id = 3
log_level = "info"
data_dir = "./data"
[network]
listen_addr = "127.0.0.1:9333"
seeds = []
max_peers = 8
[storage]
path = "./data/rocksdb"
[rpc]
enabled = true
http_port = 18545
ws_port = 18546
max_connections = 12
request_timeout_ms = 1500
requests_per_minute = 120
agent_enabled = true
agent_port = 19002
agent_signer = "node_seed"
agent_batch_executor = "sc1batch"
agent_ttl_blocks = 720
"#;
        let cfg: Config = toml::from_str(with_rpc).expect("[rpc] must parse");
        assert!(cfg.rpc.enabled);
        assert_eq!(cfg.rpc.http_port, 18545);
        assert_eq!(cfg.rpc.ws_port, 18546);
        assert_eq!(cfg.rpc.max_connections, 12);
        assert_eq!(cfg.rpc.request_timeout_ms, 1500);
        assert!(cfg.rpc.agent_enabled);
        assert_eq!(cfg.rpc.agent_port, 19002);
        assert_eq!(cfg.rpc.agent_signer, "node_seed");
        assert_eq!(cfg.rpc.agent_batch_executor, "sc1batch");
        assert_eq!(cfg.rpc.agent_ttl_blocks, 720);
        cfg.validate().expect("valid rpc settings must validate");
    }

    #[test]
    fn rpc_config_rejects_invalid_ports_limits_and_timeout() {
        let mut cfg = Config::default();
        cfg.rpc.http_port = 0;
        assert!(cfg.validate().is_err());
        cfg.rpc.http_port = 8545;
        cfg.rpc.ws_port = 8545;
        assert!(cfg.validate().is_err());
        cfg.rpc.ws_port = 8546;
        cfg.rpc.max_connections = 0;
        assert!(cfg.validate().is_err());
        cfg.rpc.max_connections = 100;
        cfg.rpc.request_timeout_ms = 0;
        assert!(cfg.validate().is_err());
        cfg.rpc.request_timeout_ms = 5_000;
        cfg.rpc.requests_per_minute = 0;
        assert!(cfg.validate().is_err());
        cfg.rpc.requests_per_minute = 600;
        cfg.rpc.agent_signer = "os_rng".into();
        assert!(cfg.validate().is_err());
        cfg.rpc.agent_signer = "none".into();
        cfg.rpc.agent_ttl_blocks = 0;
        assert!(cfg.validate().is_err());
        cfg.rpc.agent_ttl_blocks = 3_600;
        cfg.rpc.agent_port = cfg.rpc.http_port;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn explorer_config_defaults_parse_and_validate() {
        let cfg = Config::default();
        assert!(!cfg.explorer.enabled);
        assert_eq!(cfg.explorer.http_port, 8547);
        assert_eq!(cfg.explorer.max_limit, 20);
        assert_eq!(cfg.explorer.scan_blocks, 1_000);
        assert_eq!(cfg.explorer.call_timeout_ms, 5_000);
        cfg.validate()
            .expect("default explorer table must validate");

        let with_explorer = r#"
network_id = 3
log_level = "info"
data_dir = "./data"
[network]
listen_addr = "127.0.0.1:9333"
seeds = []
max_peers = 8
[storage]
path = "./data/rocksdb"
[explorer]
enabled = true
http_port = 18547
requests_per_minute = 120
max_limit = 40
scan_blocks = 500
allowed_origins = ["http://localhost:5173"]
cache_max_age_secs = 60
call_timeout_ms = 2_500
"#;
        let cfg: Config = toml::from_str(with_explorer).expect("[explorer] must parse");
        assert!(cfg.explorer.enabled);
        assert_eq!(cfg.explorer.http_port, 18547);
        assert_eq!(cfg.explorer.requests_per_minute, 120);
        assert_eq!(cfg.explorer.max_limit, 40);
        assert_eq!(cfg.explorer.scan_blocks, 500);
        assert_eq!(cfg.explorer.allowed_origins, ["http://localhost:5173"]);
        assert_eq!(cfg.explorer.cache_max_age_secs, 60);
        assert_eq!(cfg.explorer.call_timeout_ms, 2_500);
        cfg.validate().expect("parsed explorer table must validate");
    }

    #[test]
    fn explorer_config_rejects_invalid_ports_and_limits() {
        let mut cfg = Config::default();
        cfg.explorer.http_port = 0;
        assert!(cfg.validate().is_err());
        cfg.explorer.http_port = cfg.rpc.http_port;
        assert!(cfg.validate().is_err());
        cfg.explorer.http_port = 8547;
        cfg.explorer.requests_per_minute = 0;
        assert!(cfg.validate().is_err());
        cfg.explorer.requests_per_minute = 600;
        cfg.explorer.max_limit = 0;
        assert!(cfg.validate().is_err());
        cfg.explorer.max_limit = 101;
        assert!(cfg.validate().is_err());
        cfg.explorer.max_limit = 20;
        cfg.explorer.scan_blocks = 0;
        assert!(cfg.validate().is_err());
        cfg.explorer.scan_blocks = 1_000;
        cfg.explorer.call_timeout_ms = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn metrics_config_defaults_off_and_parses_table() {
        let cfg = Config::default();
        assert!(!cfg.metrics.enabled);
        assert_eq!(cfg.metrics.port, 9595);
        assert_eq!(cfg.metrics.listen_addr().port(), 9595);

        let parsed: Config = toml::from_str(
            r#"
network_id = 3
log_level = "info"
data_dir = "./data"

[network]
listen_addr = "127.0.0.1:8081"
seeds = []
max_peers = 50

[storage]
path = "./data/rocksdb"

[metrics]
enabled = true
port = 9600
otlp_endpoint = "http://127.0.0.1:4317"
"#,
        )
        .expect("metrics table");
        assert!(parsed.metrics.enabled);
        assert_eq!(parsed.metrics.port, 9600);
        assert_eq!(
            parsed.metrics.otlp_endpoint.as_deref(),
            Some("http://127.0.0.1:4317")
        );
        parsed
            .validate()
            .expect("parsed metrics table must validate");
    }

    #[test]
    fn metrics_config_rejects_colliding_and_zero_ports() {
        let mut cfg = Config::default();
        cfg.metrics.port = 0;
        assert!(cfg.validate().is_err());
        cfg.metrics.port = cfg.rpc.http_port;
        assert!(cfg.validate().is_err());
        cfg.metrics.port = cfg.rpc.ws_port;
        assert!(cfg.validate().is_err());
        cfg.metrics.port = cfg.explorer.http_port;
        assert!(cfg.validate().is_err());
        cfg.metrics.port = cfg.indexer.http_port;
        assert!(cfg.validate().is_err());
        cfg.metrics.enabled = true;
        cfg.metrics.port = 9595;
        cfg.validate().expect("opt-in metrics table must validate");
    }

    #[test]
    fn metrics_otlp_endpoint_is_validated() {
        let mut cfg = Config::default();
        cfg.metrics.otlp_endpoint = Some("ftp://collector:4317".into());
        assert!(cfg.validate().is_err());
        cfg.metrics.otlp_endpoint = Some("http://collector:4317".into());
        cfg.validate().expect("http OTLP endpoint must validate");
        cfg.metrics.otlp_endpoint = None;
        cfg.validate()
            .expect("absent OTLP endpoint keeps the local ring");
    }

    #[test]
    fn mcp_max_page_defaults_to_64_and_parses_table() {
        let cfg = Config::default();
        assert_eq!(cfg.mcp.max_page, 64);
        // S5-mcp-P02 (amendment 16): streamable HTTP is opt-in, default off.
        assert!(!cfg.mcp.streamable_http);
        cfg.validate().expect("default [mcp] table must validate");

        let parsed: Config = toml::from_str(
            r#"
network_id = 3
log_level = "info"
data_dir = "./data"

[network]
listen_addr = "127.0.0.1:8081"
seeds = []
max_peers = 50

[storage]
path = "./data/rocksdb"

[mcp]
enabled = true
transport = "http-sse"
http_listen = "127.0.0.1:9001"
max_page = 128
streamable_http = true
"#,
        )
        .expect("mcp table");
        assert_eq!(parsed.mcp.max_page, 128);
        assert!(parsed.mcp.streamable_http);
        parsed.validate().expect("parsed [mcp] table must validate");
    }

    #[test]
    fn mcp_max_page_zero_and_oversize_are_rejected() {
        for max_page in [0usize, 4097] {
            let cfg = Config {
                mcp: McpConfig {
                    max_page,
                    ..Default::default()
                },
                ..Default::default()
            };
            let err = cfg.validate().expect_err("max_page must be bounded");
            assert!(err.to_string().contains("mcp.max_page"), "{err:?}");
        }
    }

    #[test]
    fn mempool_encrypted_mode_defaults_off_parses_and_mainnet_fails_closed() {
        // S5-core-P04 (ADR-0040): opt-in, default off.
        let cfg = Config::default();
        assert!(!cfg.mempool.encrypted_mode);

        let parsed: Config = toml::from_str(
            r#"
network_id = 3
log_level = "info"
data_dir = "./data"

[network]
listen_addr = "127.0.0.1:8081"
seeds = []
max_peers = 50

[storage]
path = "./data/rocksdb"

[mempool]
encrypted_mode = true
"#,
        )
        .expect("[mempool] table");
        assert!(parsed.mempool.encrypted_mode);
        parsed
            .validate()
            .expect("regtest encrypted mode is allowed");

        let mainnet = Config {
            network_id: 1,
            mempool: MempoolConfig {
                encrypted_mode: true,
            },
            ..Default::default()
        };
        let err = mainnet
            .validate()
            .expect_err("mainnet encrypted mode must fail closed");
        assert!(
            err.to_string().contains("mempool.encrypted_mode"),
            "{err:?}"
        );

        let testnet = Config {
            network_id: 2,
            mempool: MempoolConfig {
                encrypted_mode: true,
            },
            ..Default::default()
        };
        assert!(
            testnet.validate().is_ok(),
            "testnet/regtest may opt in (activation still SCIP-gated)"
        );
    }

    #[test]
    fn rate_limit_encrypted_tx_bucket_defaults_and_validates() {
        let cfg = Config::default();
        assert_eq!(cfg.network.rate_limit_per_type.encrypted_tx, "1000/10s");
        let resolved = cfg.rate_limit_config();
        assert_eq!(resolved.encrypted_tx.capacity, 1000);
        assert_eq!(resolved.encrypted_tx.refill, 100);

        let mut bad = Config::default();
        bad.network.rate_limit_per_type.encrypted_tx = "nope".into();
        let err = bad.validate().expect_err("malformed spec must fail");
        assert!(
            err.to_string().contains("rate_limit_per_type.encrypted_tx"),
            "{err:?}"
        );
    }

    #[test]
    fn paymaster_config_defaults_parse_and_validate_fail_closed() {
        // S5-core-P06 (ADR-0032): opt-in, deterministic height windows.
        let cfg = Config::default();
        assert!(!cfg.paymaster.enabled);
        assert_eq!(cfg.paymaster.contract, "sc1paymaster");
        assert_eq!(cfg.paymaster.quota_window_blocks, 2016);
        assert_eq!(cfg.paymaster.per_agent_quota, 10);
        assert_eq!(cfg.paymaster.max_gas_per_op, 500_000);
        assert_eq!(cfg.paymaster.deposit_floor, 1000);
        assert!(cfg.paymaster.whitelist.is_empty());
        assert!(cfg.paymaster.allowed_methods.is_empty());
        assert_eq!(cfg.paymaster.rate_limit_per_minute, 60);
        cfg.validate().expect("default config is valid");

        let parsed: Config = toml::from_str(
            r#"
network_id = 3
log_level = "info"
data_dir = "./data"

[network]
listen_addr = "127.0.0.1:8081"
seeds = []
max_peers = 50

[storage]
path = "./data/rocksdb"

[paymaster]
enabled = true
contract = "sc1custom"
quota_window_blocks = 100
per_agent_quota = 3
max_gas_per_op = 200_000
deposit_floor = 2000
whitelist = ["sc1agent"]
allowed_methods = ["0xa9059cbb"]
rate_limit_per_minute = 30
"#,
        )
        .expect("[paymaster] table");
        assert!(parsed.paymaster.enabled);
        assert_eq!(parsed.paymaster.contract, "sc1custom");
        assert_eq!(parsed.paymaster.whitelist, vec!["sc1agent"]);
        assert_eq!(parsed.paymaster.allowed_methods, vec!["0xa9059cbb"]);
        parsed.validate().expect("valid paymaster config");

        let mut below_floor = Config::default();
        below_floor.paymaster.deposit_floor = strangecoin_core::aa::PAYMASTER_DEPOSIT_FLOOR - 1;
        let err = below_floor
            .validate()
            .expect_err("floor below consensus floor fails closed");
        assert!(
            err.to_string().contains("paymaster.deposit_floor"),
            "{err:?}"
        );

        for bad in [
            PaymasterConfig {
                quota_window_blocks: 0,
                ..PaymasterConfig::default()
            },
            PaymasterConfig {
                per_agent_quota: 0,
                ..PaymasterConfig::default()
            },
            PaymasterConfig {
                max_gas_per_op: 0,
                ..PaymasterConfig::default()
            },
        ] {
            let mut bad = bad;
            bad.enabled = true;
            let cfg = Config {
                paymaster: bad,
                ..Config::default()
            };
            let err = cfg
                .validate()
                .expect_err("enabled requires nonzero budgets");
            assert!(err.to_string().contains("[paymaster] enabled"), "{err:?}");
        }
    }
}
