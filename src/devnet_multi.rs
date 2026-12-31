//! S5-acp-P02 / ADR-0028 Amendment H: multi-node P2P agent devnet.
//!
//! Starts N real nodes (each with an isolated RocksDB directory, deterministic
//! Ed25519 identity from a fixed seed, loopback P2P/RPC ports and a live Noise
//! connection mesh) inside one tokio runtime. Node 0 is the bootstrap peer and
//! funder; its committed state is shared with the other nodes via a
//! commitment-verified regtest snapshot so every node starts from the same tip.
//!
//! Determinism: `timestamp = height × 1s`, no `SystemTime`/`OsRng` in derived
//! state, no wall-clock deadlines. Port numbers and data directories are
//! injected parameters; they never enter any consensus or JSONL value.

#![cfg(all(feature = "net", feature = "vm-wasm"))]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tracing::{debug, info};

use crate::blockchain::BlockchainFacade;
use crate::config::StorageConfig;
use crate::devnet_core::{
    deploy_escrow_vault, dev_account_address, dev_account_secret, devnet_timestamp,
    fork_from_snapshot, mine_instant, prefund_devnet, DEVNET_CHAIN_ID, DEVNET_ONLY_MNEMONIC,
    DEVNET_PREFUND_ACCOUNTS,
};
use crate::events::EventBus;
use crate::network::RateLimitConfig;
use crate::storage::{Cf, MetaNonceStore};
use crate::{announce_new_block, Block, MiningTask, Node};
use strangecoin_core::types::Transaction;
use strangecoin_net::protocol::hello::Capability;
use strangecoin_net::{
    AgentId, ConnectionContext, NodeId, NodeKeypair, PeerManager, PeerManagerConfig,
};
use strangecoin_wallet::{derive_secret_key, DerivationPath, Language, Mnemonic};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
/// Devnet-only relaxation of the Sybil per-IP-range cap: all real nodes live
/// on loopback, so the production cap of 8 would reject a 10-node mesh.
const DEVNET_MAX_PER_IP_RANGE: usize = 32;
const DEVNET_MAX_CONNECTIONS: usize = 64;

/// Parameters of a multi-node P2P agent devnet.
#[derive(Debug, Clone)]
pub struct MultiNodeDevnetConfig {
    pub nodes: u32,
    pub agents: u32,
    pub fund: u64,
    pub base_p2p_port: u16,
    pub base_rpc_port: u16,
    /// Optional persistent base directory; `None` uses an auto-removed temp dir.
    pub data_dir: Option<PathBuf>,
}

impl Default for MultiNodeDevnetConfig {
    fn default() -> Self {
        Self {
            nodes: 3,
            agents: 3,
            fund: 1000,
            base_p2p_port: 19_081,
            base_rpc_port: 18_545,
            data_dir: None,
        }
    }
}

impl MultiNodeDevnetConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.nodes < 2 || self.nodes as usize > DEVNET_PREFUND_ACCOUNTS {
            return Err(format!(
                "--nodes must be 2..={DEVNET_PREFUND_ACCOUNTS} for a P2P devnet"
            ));
        }
        if self.agents < 1 || self.agents as usize > DEVNET_PREFUND_ACCOUNTS {
            return Err(format!("--agents must be 1..={DEVNET_PREFUND_ACCOUNTS}"));
        }
        if self.fund < 1 || self.fund > 1000 {
            return Err(format!("--fund must be 1..=1000, got {}", self.fund));
        }
        let span = self.nodes - 1;
        if self.base_p2p_port as u32 + span > u16::MAX as u32
            || self.base_rpc_port as u32 + span > u16::MAX as u32
        {
            return Err("base port range overflows u16".into());
        }
        if self.base_p2p_port as u32 + span >= self.base_rpc_port as u32
            && self.base_rpc_port as u32 + span >= self.base_p2p_port as u32
        {
            return Err("P2P and RPC port ranges overlap".into());
        }
        Ok(())
    }
}

/// JSONL record emitted by `--nodes N` (superset of the AI-P05 single-mode
/// record: existing keys are unchanged).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AgentBootstrapRecord {
    pub index: usize,
    pub agent_id: String,
    pub address: String,
    pub acp_agent_id: String,
    pub txid: String,
    pub node: usize,
    pub p2p_addr: String,
    pub relay_peers: Vec<String>,
}

struct LiveNode {
    node: Node,
    p2p_addr: SocketAddr,
    rpc_port: u16,
    node_id: NodeId,
    peer_manager: Arc<PeerManager>,
    event_bus: Arc<EventBus>,
}

struct OwnedTempDir(PathBuf);

impl OwnedTempDir {
    fn new() -> Result<Self, String> {
        let name = format!(
            "strangecoin-agent-devnet-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path)
            .map_err(|err| format!("cannot create devnet dir {}: {err}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for OwnedTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Live N-node devnet; dropping it sets the shutdown flags and releases the
/// per-run data directory.
pub struct MultiNodeDevnet {
    _dir: Option<OwnedTempDir>,
    nodes: Vec<LiveNode>,
    pub records: Vec<AgentBootstrapRecord>,
    pub escrow_vault: String,
}

impl MultiNodeDevnet {
    /// Start N real nodes, wire the full Noise P2P mesh and bootstrap M agents.
    pub async fn start(config: MultiNodeDevnetConfig) -> Result<Self, String> {
        config.validate()?;
        let dir = if config.data_dir.is_some() {
            None
        } else {
            Some(OwnedTempDir::new()?)
        };
        let base = match &config.data_dir {
            Some(path) => {
                std::fs::create_dir_all(path)
                    .map_err(|err| format!("cannot create devnet dir {}: {err}", path.display()))?;
                path.clone()
            }
            None => dir.as_ref().expect("auto devnet dir").0.clone(),
        };
        let n = config.nodes as usize;
        for i in 0..n {
            let node_dir = base.join(format!("node-{i}"));
            std::fs::create_dir_all(&node_dir)
                .map_err(|err| format!("cannot create {}: {err}", node_dir.display()))?;
        }
        // Reserve every P2P port up front so N nodes never race on bind.
        let mut listeners = Vec::with_capacity(n);
        for i in 0..n {
            let port = config.base_p2p_port + i as u16;
            let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
                .await
                .map_err(|err| format!("cannot bind devnet P2P port {port}: {err}"))?;
            listeners.push(listener);
        }

        // Node 0 mines the deterministic prefund + EscrowVault deployment;
        // every other node bootstraps from its commitment-verified snapshot.
        let bootstrap = BlockchainFacade::open_local(&base.join("node-0"), DEVNET_CHAIN_ID);
        bootstrap.set_allow_grant_blocks(true);
        bootstrap.set_allow_zero_state_root(true);
        bootstrap
            .set_devnet_enabled(true)
            .map_err(|err| err.to_string())?;
        prefund_devnet(&bootstrap).map_err(|err| err.to_string())?;
        let escrow_vault = deploy_escrow_vault(&bootstrap).map_err(|err| err.to_string())?;
        let snapshot_path = base.join("devnet.scsnap");
        crate::storage::export_snapshot(
            bootstrap.storage_engine().as_ref(),
            &snapshot_path,
            DEVNET_CHAIN_ID,
        )
        .map_err(|err| format!("devnet snapshot export failed: {err}"))?;
        drop(bootstrap);

        for i in 1..n {
            fork_from_snapshot(&snapshot_path, &base.join(format!("node-{i}")))
                .map_err(|err| err.to_string())?;
        }

        let mut nodes = Vec::with_capacity(n);
        for i in 0..n {
            let p2p_addr = SocketAddr::new(LOOPBACK, config.base_p2p_port + i as u16);
            let rpc_port = config.base_rpc_port + i as u16;
            let storage = StorageConfig {
                path: base.join(format!("node-{i}")),
                block_cache_capacity: 0,
            };
            let identity = NodeKeypair::from_seed([i as u8; 32]);
            let node_id = identity.node_id();
            let pm_config = PeerManagerConfig {
                max_connections: DEVNET_MAX_CONNECTIONS,
                max_per_ip_range: DEVNET_MAX_PER_IP_RANGE,
                local_capabilities: strangecoin_net::protocol::hello::STAGE2_CAPABILITIES
                    | Capability::AcpRelay.bit()
                    | Capability::AcpRelayRecipient.bit(),
                ..PeerManagerConfig::default()
            };
            let peer_manager = Arc::new(PeerManager::new(pm_config, identity));
            let event_bus = Arc::new(EventBus::new());
            let (mining_tx, mining_rx) = tokio::sync::mpsc::unbounded_channel::<MiningTask>();
            drop(mining_tx);
            let node = Node::new(
                p2p_addr.to_string(),
                mining_rx,
                rpc_port,
                Arc::clone(&event_bus),
                DEVNET_CHAIN_ID,
                RateLimitConfig::default(),
                Arc::clone(&peer_manager),
                storage,
                Some(escrow_vault.clone()),
                0,
                [0xAB; 32],
            );
            node.blockchain.set_allow_grant_blocks(true);
            node.blockchain.set_allow_zero_state_root(true);
            node.blockchain
                .set_devnet_enabled(true)
                .map_err(|err| err.to_string())?;
            nodes.push(LiveNode {
                node,
                p2p_addr,
                rpc_port,
                node_id,
                peer_manager,
                event_bus,
            });
        }

        for (live, listener) in nodes.iter_mut().zip(listeners) {
            live.node
                .start_server_on(listener, dummy_sync_sender())
                .await;
        }
        // Full mesh (j dials i for i<j): every relay node is connected to both
        // source and destination, so S5-acp-P01 third-peer relay is live.
        for j in 1..n {
            for i in 0..j {
                let target_addr = nodes[i].p2p_addr;
                let target_id = nodes[i].node_id;
                let pm = Arc::clone(&nodes[j].peer_manager);
                let conn = pm
                    .connect_to_peer(target_addr, Some(target_id))
                    .await
                    .map_err(|err| format!("devnet P2P dial {j} -> {i} failed: {err}"))?;
                let Some(connection) = pm.connection(&conn) else {
                    return Err(format!("devnet peer {conn} missing after dial"));
                };
                let ctx = self_connection_context(&nodes[j], pm);
                tokio::spawn(strangecoin_net::run_connection(connection, ctx));
            }
        }

        // Fund M agents from node 0's prefunded DEV accounts, announcing every
        // crafted block so the P2P mesh converges all nodes to the same tip.
        let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English)
            .map_err(|err| format!("bad DEVNET ONLY mnemonic: {err}"))?;
        let seed = mnemonic.to_seed("");
        let mut records = Vec::with_capacity(config.agents as usize);
        for index in 0..config.agents as usize {
            let agent_id = format!("agent-{index}");
            let path = DerivationPath::agent_root(&agent_id)
                .map_err(|err| format!("agent HD path: {err}"))?;
            let secret =
                derive_secret_key(&seed, &path).map_err(|err| format!("agent key: {err}"))?;
            let secp = secp256k1::Secp256k1::signing_only();
            let public = secp256k1::PublicKey::from_secret_key(&secp, &secret);
            let address = strangecoin_core::address::encode_address(&public, DEVNET_CHAIN_ID)
                .map_err(|err| format!("agent address: {err}"))?;
            let acp_agent_id = AgentId(public.serialize()).to_hex();
            // Agents live on non-funder nodes; node 0 is seed + relay + funder.
            let assigned = 1 + (index % (n - 1));
            let funder_index = index as u32;
            let source = dev_account_address(funder_index).map_err(|err| err.to_string())?;
            let source_sk = dev_account_secret(funder_index).map_err(|err| err.to_string())?;
            let funder = &nodes[0].node.blockchain;
            let nonce = funder.get_nonce(&source) + 1;
            let mut tx =
                Transaction::transfer(&source, &address, config.fund, nonce, DEVNET_CHAIN_ID);
            crate::test_support::sign_transaction(&mut tx, &source_sk);
            funder.apply_tx(tx.clone()).map_err(|err| err.to_string())?;
            let height = funder.tip().map(|b| b.index + 1).unwrap_or(1);
            crate::test_support::craft_block_at(funder, vec![tx.clone()], devnet_timestamp(height));
            funder.save_state();
            let hash = funder.tip().map(|b| b.hash).unwrap_or_default();
            announce_new_block(
                &hash,
                &nodes[0].peer_manager,
                &nodes[0].node.gossip_state,
                &nodes[0].node.blockchain,
            );
            let txid = strangecoin_core::serialize::txid(&tx);
            let relay_peers = (0..n)
                .filter(|r| *r != assigned && *r != 0)
                .map(|r| nodes[r].p2p_addr.to_string())
                .collect();
            records.push(AgentBootstrapRecord {
                index,
                agent_id,
                address,
                acp_agent_id,
                txid: hex::encode(txid),
                node: assigned,
                p2p_addr: nodes[assigned].p2p_addr.to_string(),
                relay_peers,
            });
        }

        let devnet = Self {
            _dir: dir,
            nodes,
            records,
            escrow_vault,
        };
        devnet.wait_for_tip_convergence(120).await?;
        info!(
            target = "devnet::multi",
            nodes = n,
            agents = config.agents,
            escrow = %devnet.escrow_vault,
            "multi-node P2P agent devnet started"
        );
        Ok(devnet)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn facade(&self, index: usize) -> Result<Arc<BlockchainFacade>, String> {
        self.nodes
            .get(index)
            .map(|live| Arc::clone(&live.node.blockchain))
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    pub fn p2p_addr(&self, index: usize) -> Result<SocketAddr, String> {
        self.nodes
            .get(index)
            .map(|live| live.p2p_addr)
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    pub fn rpc_port(&self, index: usize) -> Result<u16, String> {
        self.nodes
            .get(index)
            .map(|live| live.rpc_port)
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    pub fn node_id(&self, index: usize) -> Result<NodeId, String> {
        self.nodes
            .get(index)
            .map(|live| live.node_id)
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    pub fn peer_manager(&self, index: usize) -> Result<Arc<PeerManager>, String> {
        self.nodes
            .get(index)
            .map(|live| Arc::clone(&live.peer_manager))
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    pub fn event_bus(&self, index: usize) -> Result<Arc<EventBus>, String> {
        self.nodes
            .get(index)
            .map(|live| Arc::clone(&live.event_bus))
            .ok_or_else(|| format!("node index {index} out of range"))
    }

    /// Mine `blocks` empty devnet blocks on `index` with injected timestamps.
    pub fn mine_on(&self, index: usize, blocks: u64) -> Result<Vec<Block>, String> {
        let facade = self.facade(index)?;
        mine_instant(&facade, blocks).map_err(|err| err.to_string())
    }

    /// Apply `tx`, include it in one deterministic crafted block on `index`
    /// (`timestamp = height × 1s`) and announce the block to the P2P mesh.
    pub fn apply_and_mine_on(&self, index: usize, tx: Transaction) -> Result<String, String> {
        let facade = self.facade(index)?;
        facade.apply_tx(tx.clone()).map_err(|err| err.to_string())?;
        let height = facade.tip().map(|b| b.index + 1).unwrap_or(1);
        crate::test_support::craft_block_at(&facade, vec![tx], devnet_timestamp(height));
        facade.save_state();
        let hash = facade.tip().map(|b| b.hash).unwrap_or_default();
        announce_new_block(
            &hash,
            &self.nodes[index].peer_manager,
            &self.nodes[index].node.gossip_state,
            &facade,
        );
        Ok(hash)
    }

    /// Heights of every node, in node order.
    pub fn heights(&self) -> Vec<u64> {
        self.nodes
            .iter()
            .map(|live| live.node.blockchain.chain_len().saturating_sub(1) as u64)
            .collect()
    }

    /// Tip convergence is height-based (no wall clock in derivation); the
    /// small poll sleep is only a wake-up trigger.
    pub async fn wait_for_tip_convergence(&self, max_polls: u32) -> Result<u64, String> {
        for _ in 0..max_polls {
            // Covers blocks mined from paths that do not publish
            // `NodeEvent::BlockApplied` (e.g. RealEscrowVault::submit).
            // GossipState dedups repeated announces per peer.
            self.announce_all_tips();
            let heights = self.heights();
            let hashes: Vec<String> = self
                .nodes
                .iter()
                .map(|live| {
                    live.node
                        .blockchain
                        .tip()
                        .map(|b| b.hash)
                        .unwrap_or_default()
                })
                .collect();
            if heights.iter().all(|h| *h == heights[0])
                && hashes.iter().all(|hash| hash == &hashes[0])
            {
                return Ok(heights[0]);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!(
            "tip did not converge within {max_polls} polls: heights={:?} hashes={:?}",
            self.heights(),
            self.nodes
                .iter()
                .map(|live| {
                    live.node
                        .blockchain
                        .tip()
                        .map(|b| format!("{}..{}", &b.hash[..8], b.index))
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
        ))
    }

    fn announce_all_tips(&self) {
        for live in &self.nodes {
            let Some(hash) = live.node.blockchain.tip().map(|block| block.hash) else {
                continue;
            };
            announce_new_block(
                &hash,
                &live.peer_manager,
                &live.node.gossip_state,
                &live.node.blockchain,
            );
        }
    }

    /// Last accepted ACP replay nonce for `(sender, counterparty)` on `node`
    /// (read-only view of the `meta` CF written by `MetaNonceStore`, BF-S5-007).
    pub fn acp_last_nonce(
        &self,
        node: usize,
        sender: AgentId,
        counterparty: AgentId,
    ) -> Result<Option<u64>, String> {
        let key = MetaNonceStore::key(sender, counterparty);
        let raw = self
            .facade(node)?
            .storage_engine()
            .get(Cf::Meta, &key)
            .map_err(|err| format!("acp nonce cf read: {err}"))?;
        match raw {
            None => Ok(None),
            Some(bytes) => {
                let value: [u8; 8] = bytes.as_slice().try_into().map_err(|_| {
                    format!("acp nonce value must be 8 BE bytes, got {}", bytes.len())
                })?;
                Ok(Some(u64::from_be_bytes(value)))
            }
        }
    }

    /// Wait until `node` has admitted an ACP frame with `nonce >= min_nonce`
    /// from `sender` to `counterparty`. State-based (write-ahead `meta` CF
    /// nonce), attempt-bounded like [`Self::wait_for_tip_convergence`]: the
    /// small poll tick is only a wake-up trigger, never a wall-clock deadline.
    pub async fn wait_for_acp_nonce(
        &self,
        node: usize,
        sender: AgentId,
        counterparty: AgentId,
        min_nonce: u64,
        max_polls: u32,
    ) -> Result<u64, String> {
        for _ in 0..max_polls {
            if let Some(last) = self.acp_last_nonce(node, sender, counterparty)? {
                if last >= min_nonce {
                    return Ok(last);
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!(
            "ACP frame (nonce >= {min_nonce}) not admitted on node {node} within {max_polls} polls: last={:?}",
            self.acp_last_nonce(node, sender, counterparty)?
        ))
    }

    /// Wait until every connection loop observed the shutdown flag and
    /// disconnected from the P2P mesh (BF-S5-007, no fixed sleep).
    pub async fn wait_for_mesh_shutdown(&self, max_polls: u32) -> Result<(), String> {
        for _ in 0..max_polls {
            if self
                .nodes
                .iter()
                .all(|live| live.peer_manager.connected_peers().is_empty())
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(format!(
            "P2P mesh did not drain within {max_polls} polls: {:?}",
            self.nodes
                .iter()
                .map(|live| live.peer_manager.connected_peers().len())
                .collect::<Vec<_>>()
        ))
    }

    /// Send a source-signed ACP wire frame through `relay_index` over live
    /// Noise connections (S5-acp-P01 relay codec); final-hop delivery uses the
    /// relay capability of the mesh.
    pub fn send_acp_via_relay(
        &self,
        origin_index: usize,
        relay_index: usize,
        inner_frame: &[u8],
    ) -> Result<(), String> {
        let relay_id = self.node_id(relay_index)?;
        let encoded = strangecoin_net::encode_relay(inner_frame, &[], 1)
            .map_err(|err| format!("relay encode: {err}"))?;
        self.peer_manager(origin_index)?
            .send_to_peer(&relay_id, &encoded)
            .map_err(|err| format!("relay send: {err}"))?;
        debug!(
            target = "devnet::multi",
            origin = origin_index,
            relay = relay_index,
            "ACP frame queued via relay"
        );
        Ok(())
    }

    /// Send a source-signed ACP wire frame directly over the live Noise
    /// connection from `origin_index` to `target_index`. Used for the
    /// settlement hop so only the escrow destination mines the release
    /// (relay broadcast is best-effort across all relay-capable peers).
    pub fn send_acp_direct(
        &self,
        origin_index: usize,
        target_index: usize,
        frame: &[u8],
    ) -> Result<(), String> {
        let target_id = self.node_id(target_index)?;
        self.peer_manager(origin_index)?
            .send_to_peer(&target_id, frame)
            .map_err(|err| format!("direct ACP send: {err}"))
    }

    pub fn shutdown(&self) {
        for live in &self.nodes {
            live.node.shutdown.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for MultiNodeDevnet {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn dummy_sync_sender() -> tokio::sync::mpsc::UnboundedSender<crate::ChainSnapshot> {
    tokio::sync::mpsc::unbounded_channel().0
}

fn self_connection_context(live: &LiveNode, pm: Arc<PeerManager>) -> ConnectionContext {
    ConnectionContext {
        peer_manager: pm,
        blockchain: live.node.blockchain.clone(),
        inbox: live
            .node
            .inbox
            .clone()
            .expect("SyncEngine inbox must be spawned before the P2P mesh"),
        gossip: Arc::clone(&live.node.gossip_state),
        rate_limiter: Arc::clone(&live.node.rate_limiter),
        reconciliation: Arc::clone(&live.node.reconciliation_state),
        shutdown: Arc::clone(&live.node.shutdown),
        acp: live.node.acp.clone(),
        snapshot_source: live.node.snapshot_source.clone(),
        witness_source: live.node.witness_source.clone(),
    }
}
