use crate::config::Config;
use crate::storage::import_snapshot_bytes;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use strangecoin_net::peer::scoring::SnapshotViolation;
use strangecoin_net::protocol::hello::Capability;
use strangecoin_net::snapshot::client::fetch_snapshot;
use strangecoin_net::{NodeKeypair, PeerManager, RateLimiter};
use strangecoin_storage::RocksDbEngine;
use tracing::warn;

pub async fn try_bootstrap(
    config: &Config,
    peer_manager: &Arc<PeerManager>,
    rate_limiter: &Arc<RateLimiter>,
    identity: &NodeKeypair,
    shutdown: &Arc<AtomicBool>,
) -> bool {
    if !config.sync.enabled {
        return false;
    }
    let mut candidates = Vec::new();
    for addr in &config.sync.snapshot_peers {
        match peer_manager.connect_to_peer(*addr, None).await {
            Ok(node_id) => {
                let capabilities = peer_manager.peer_capabilities(&node_id).unwrap_or(0);
                if capabilities & Capability::Snapshot.bit() == 0 {
                    peer_manager.disconnect_peer(&node_id);
                    continue;
                }
                let height = peer_manager.peer_advertised_height(&node_id).unwrap_or(0);
                candidates.push((*addr, node_id, height));
            }
            Err(err) => {
                warn!(target = "net::snapshot", peer = %addr, error = %err, "snapshot peer unavailable");
            }
        }
    }
    let Some(reference_tip) = candidates.iter().map(|(_, _, height)| *height).max() else {
        warn!(
            target = "net::snapshot",
            "no snapshot-capable peer, falling back to full replay"
        );
        return false;
    };
    if reference_tip == 0 {
        warn!(
            target = "net::snapshot",
            "snapshot peers advertise no height, falling back to full replay"
        );
        for (_, node_id, _) in &candidates {
            peer_manager.disconnect_peer(node_id);
        }
        return false;
    }

    let mut imported = false;
    for (addr, node_id, _) in &candidates {
        let fetched = match fetch_snapshot(
            *addr,
            config.network_id,
            identity,
            0,
            reference_tip,
            config.sync.max_age_blocks,
            rate_limiter,
            peer_manager,
            *node_id,
            shutdown,
        )
        .await
        {
            Ok(fetched) => fetched,
            Err(err) => {
                warn!(target = "net::snapshot", peer = %addr, error = %err, "wire snapshot fetch failed");
                continue;
            }
        };
        if let Err(err) = std::fs::create_dir_all(&config.storage.path) {
            warn!(target = "net::snapshot", error = %err, "snapshot storage path unavailable");
            break;
        }
        let engine = match RocksDbEngine::open(&config.storage.path) {
            Ok(engine) => engine,
            Err(err) => {
                warn!(target = "net::snapshot", error = %err, "snapshot storage open failed");
                break;
            }
        };
        match import_snapshot_bytes(&engine, &fetched.bytes, config.network_id) {
            Ok(header) => {
                tracing::info!(
                    target = "net::snapshot",
                    peer = %addr,
                    height = header.height,
                    "wire snapshot imported; full replay avoided"
                );
                imported = true;
            }
            Err(err) => {
                warn!(target = "net::snapshot", peer = %addr, error = %err, "wire snapshot verification/import failed");
                peer_manager
                    .record_snapshot_violation(*node_id, SnapshotViolation::CorruptCommitment);
            }
        }
        drop(engine);
        if imported {
            break;
        }
    }
    for (_, node_id, _) in &candidates {
        peer_manager.disconnect_peer(node_id);
    }
    imported
}
