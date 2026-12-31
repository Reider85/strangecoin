//! S4-core-P04: local devnet CLI (`strangecoin devnet` / `sc devnet`).
//!
//! `start` runs an isolated regtest node with only the JSON-RPC listener:
//! no P2P, no sync, no PoW worker, no GUI. `mine N` talks to a running
//! devnet over `sc_devnetMine`. `fork <file>` is an alias for
//! `start --fork-from-snapshot <file>` — never a "mainnet fork".

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::devnet_core::{
    dev_account_addresses, DEVNET_CHAIN_ID, DEVNET_MINE_MAX_BLOCKS, DEVNET_PREFUND_AMOUNT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevnetAction {
    Start,
    Mine,
    Fork,
    /// S5-core-P01: regtest-only direct SCIP activation override.
    ScipActivate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevnetArgs {
    pub action: DevnetAction,
    pub data_dir: PathBuf,
    pub rpc_port: u16,
    pub ws_port: u16,
    pub snapshot: Option<PathBuf>,
    pub blocks: u64,
    /// AI-P08: deploy the real EscrowVault in a crafted block on start.
    pub deploy_escrow: bool,
    /// BF-S4-P06 (ADR-0036 Amendment C): opt-in read-only explorer listener
    /// on the same facade as the RPC server. `None` keeps legacy behavior.
    pub explorer_port: Option<u16>,
    /// `devnet scip activate <id> --at <height>` (S5-core-P01).
    pub scip_id: u32,
    pub activation_height: u64,
    /// S5-core-P04: enable the opt-in encrypted mempool with a deterministic
    /// DEVNET ONLY trusted key holder and force SCIP-5 at the next height.
    pub encrypted_mode: bool,
    /// S5-core-P05: opt-in AA bundler with deterministic DEVNET ONLY key and
    /// forced SCIP-3..6 activations at small heights.
    pub aa_bundler: bool,
}

fn flag(args: &[String], name: &str) -> Result<Option<String>, String> {
    let mut value = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == name {
            if value.is_some() {
                return Err(format!("duplicate flag `{name}`"));
            }
            value = Some(
                iter.next()
                    .ok_or_else(|| format!("flag `{name}` needs a value"))?
                    .clone(),
            );
        }
    }
    Ok(value)
}

/// Parse `devnet <action> …`. Positional arguments are `mine <N>` and
/// `fork <file>`; every other option is `--key value` with an explicit
/// denylist so typos fail closed.
pub fn parse_args(args: &[String]) -> Result<DevnetArgs, String> {
    let action = match args.first().map(String::as_str) {
        Some("start") => DevnetAction::Start,
        Some("mine") => DevnetAction::Mine,
        Some("fork") => DevnetAction::Fork,
        Some("scip") => {
            if args.get(1).map(String::as_str) != Some("activate") {
                return Err("usage: devnet scip activate <id> --at <height>".into());
            }
            DevnetAction::ScipActivate
        }
        Some(other) => return Err(format!("unknown devnet action `{other}`")),
        None => return Err("missing devnet action (start|mine|fork|scip activate)".into()),
    };

    let mut rest = Vec::new();
    if action == DevnetAction::ScipActivate {
        rest.extend_from_slice(&args[3..]);
    } else if action == DevnetAction::Mine || action == DevnetAction::Fork {
        let positional = args
            .get(1)
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| match action {
                DevnetAction::Mine => "devnet mine needs a block count".to_string(),
                _ => "devnet fork needs a snapshot file".to_string(),
            })?;
        rest.push(positional.clone());
        rest.extend_from_slice(&args[2..]);
    } else {
        rest.extend_from_slice(&args[1..]);
    }

    for arg in &rest {
        if let Some(name) = arg.strip_prefix("--") {
            if !matches!(
                name,
                "data-dir"
                    | "rpc-port"
                    | "ws-port"
                    | "fork-from-snapshot"
                    | "blocks"
                    | "deploy-escrow"
                    | "explorer-port"
                    | "at"
                    | "encrypted"
                    | "aa-bundler"
            ) {
                return Err(format!("unknown devnet flag `--{name}`"));
            }
        }
    }

    let data_dir = flag(&rest, "--data-dir")?
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./devnet"));
    let rpc_port = parse_port(flag(&rest, "--rpc-port")?.as_deref(), 8545)?;
    let ws_port = parse_port(flag(&rest, "--ws-port")?.as_deref(), 8546)?;
    if rpc_port == ws_port {
        return Err("--rpc-port and --ws-port must differ".into());
    }
    let mut snapshot = flag(&rest, "--fork-from-snapshot")?.map(PathBuf::from);
    let blocks_flag = flag(&rest, "--blocks")?;
    let mut blocks = match &blocks_flag {
        Some(raw) => raw
            .parse::<u64>()
            .map_err(|_| format!("invalid --blocks value `{raw}`"))?,
        None => 1,
    };

    if action == DevnetAction::Fork {
        if snapshot.is_some() {
            return Err("devnet fork takes exactly one snapshot file".into());
        }
        snapshot = Some(PathBuf::from(&rest[0]));
    }
    if action == DevnetAction::Mine {
        blocks = rest[0]
            .parse::<u64>()
            .map_err(|_| format!("invalid block count `{}`", rest[0]))?;
    }
    if blocks == 0 || blocks > DEVNET_MINE_MAX_BLOCKS {
        return Err(format!(
            "block count must be in 1..={DEVNET_MINE_MAX_BLOCKS}"
        ));
    }
    if action == DevnetAction::Start && blocks_flag.is_some() {
        return Err("--blocks is only valid with `devnet mine`".into());
    }
    if action == DevnetAction::Mine && snapshot.is_some() {
        return Err("--fork-from-snapshot is only valid with `devnet start`".into());
    }
    let (scip_id, activation_height) = if action == DevnetAction::ScipActivate {
        let raw_id = args
            .get(2)
            .ok_or_else(|| "devnet scip activate needs an id".to_string())?;
        let id = raw_id
            .parse::<u32>()
            .map_err(|_| format!("invalid SCIP id `{raw_id}`"))?;
        if id == 0 || id > strangecoin_core::governance::SCIP_MAX_ID {
            return Err(format!(
                "SCIP id must be in 1..={}",
                strangecoin_core::governance::SCIP_MAX_ID
            ));
        }
        let raw_height = flag(&rest, "--at")?
            .ok_or_else(|| "devnet scip activate needs --at <height>".to_string())?;
        let height = raw_height
            .parse::<u64>()
            .map_err(|_| format!("invalid activation height `{raw_height}`"))?;
        (id, height)
    } else {
        (0, 0)
    };

    let deploy_escrow = rest
        .iter()
        .filter(|arg| arg.as_str() == "--deploy-escrow")
        .count();
    if deploy_escrow > 1 {
        return Err("duplicate flag `--deploy-escrow`".into());
    }
    if deploy_escrow == 1 && action != DevnetAction::Start {
        return Err("--deploy-escrow is only valid with `devnet start`".into());
    }
    let explorer_port = flag(&rest, "--explorer-port")?
        .as_deref()
        .map(|raw| parse_port(Some(raw), 0))
        .transpose()?;
    if let Some(port) = explorer_port {
        if port == rpc_port || port == ws_port {
            return Err("--explorer-port must differ from --rpc-port and --ws-port".into());
        }
        if action != DevnetAction::Start {
            return Err("--explorer-port is only valid with `devnet start`".into());
        }
    }

    let encrypted = rest
        .iter()
        .filter(|arg| arg.as_str() == "--encrypted")
        .count();
    if encrypted > 1 {
        return Err("duplicate flag `--encrypted`".into());
    }
    if encrypted == 1 && action != DevnetAction::Start {
        return Err("--encrypted is only valid with `devnet start`".into());
    }

    let aa_bundler = rest
        .iter()
        .filter(|arg| arg.as_str() == "--aa-bundler")
        .count();
    if aa_bundler > 1 {
        return Err("duplicate flag `--aa-bundler`".into());
    }
    if aa_bundler == 1 && action != DevnetAction::Start {
        return Err("--aa-bundler is only valid with `devnet start`".into());
    }

    Ok(DevnetArgs {
        action,
        data_dir,
        rpc_port,
        ws_port,
        snapshot,
        blocks,
        deploy_escrow: deploy_escrow == 1,
        explorer_port,
        scip_id,
        activation_height,
        encrypted_mode: encrypted == 1,
        aa_bundler: aa_bundler == 1,
    })
}

fn parse_port(raw: Option<&str>, default: u16) -> Result<u16, String> {
    match raw {
        None => Ok(default),
        Some(value) => value
            .parse::<u16>()
            .map_err(|_| format!("invalid port `{value}`"))
            .and_then(|port| {
                if port == 0 {
                    Err("port 0 is not allowed".into())
                } else {
                    Ok(port)
                }
            }),
    }
}

fn rpc_call(port: u16, body: &serde_json::Value) -> Result<serde_json::Value, String> {
    use std::io::{Read, Write};

    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port))
        .map_err(|err| format!("devnet RPC on port {port} is not reachable: {err}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .map_err(|err| err.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(15)))
        .map_err(|err| err.to_string())?;
    let payload = body.to_string();
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .map_err(|err| err.to_string())?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or("malformed devnet RPC response (no header terminator)")?;
    serde_json::from_slice(&response[split + 4..])
        .map_err(|err| format!("malformed devnet RPC response: {err}"))
}

fn command_mine(args: &DevnetArgs) -> Result<(), String> {
    let chain = rpc_call(
        args.rpc_port,
        &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "eth_chainId", "params": []}),
    )?;
    if let Some(error) = chain.get("error") {
        return Err(format!("eth_chainId failed: {error}"));
    }
    let chain_hex = chain["result"]
        .as_str()
        .ok_or("eth_chainId returned no result")?;
    let chain_id = u64::from_str_radix(chain_hex.trim_start_matches("0x"), 16)
        .map_err(|err| format!("invalid eth_chainId `{chain_hex}`: {err}"))?;
    if chain_id != DEVNET_CHAIN_ID as u64 {
        return Err(format!(
            "refusing to mine: RPC endpoint is chain_id {chain_id}, devnet requires {DEVNET_CHAIN_ID}"
        ));
    }

    let response = rpc_call(
        args.rpc_port,
        &serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "sc_devnetMine",
            "params": [format!("0x{:x}", args.blocks)],
        }),
    )?;
    if let Some(error) = response.get("error") {
        return Err(format!("sc_devnetMine failed: {error}"));
    }
    let result = serde_json::to_string(&response["result"])
        .map_err(|err| format!("failed to encode devnet mine result: {err}"))?;
    println!("{result}");
    Ok(())
}

#[cfg(feature = "rpc")]
pub async fn run(args: &[String]) -> Result<(), String> {
    let parsed = parse_args(args)?;
    match parsed.action {
        DevnetAction::Mine => command_mine(&parsed),
        DevnetAction::Start | DevnetAction::Fork => command_start(&parsed).await,
        DevnetAction::ScipActivate => command_scip_activate(&parsed),
    }
}

#[cfg(not(feature = "rpc"))]
pub async fn run(_args: &[String]) -> Result<(), String> {
    Err("devnet requires the `rpc` feature (rebuild without --no-default-features)".into())
}

#[cfg(feature = "rpc")]
fn command_scip_activate(args: &DevnetArgs) -> Result<(), String> {
    use crate::storage::{
        codec, meta_key, scip_registry, Cf, RocksDbEngine, StorageEngine, META_CHAIN_ID,
    };
    use strangecoin_core::governance::ActivationRecord;

    let engine = RocksDbEngine::open(&args.data_dir).map_err(|e| e.to_string())?;
    let chain_id = engine
        .get(Cf::Meta, &meta_key(META_CHAIN_ID))
        .map_err(|e| e.to_string())?
        .map(|raw| codec::decode_u32(&raw))
        .transpose()
        .map_err(|e| e.to_string())?;
    // Fail-closed: mainnet/testnet (and databases without a chain id) never
    // accept a forced activation — only a regtest devnet database does.
    if chain_id != Some(DEVNET_CHAIN_ID) {
        return Err(
            "SCIP override is only available on a regtest devnet (chain_id 3); refusing".into(),
        );
    }
    let version = crate::governance::STAGE5_SCIP_VERSIONS
        .iter()
        .find(|(id, _)| *id == args.scip_id)
        .map(|(_, v)| *v)
        .ok_or_else(|| format!("SCIP-{} is not tracked by this build", args.scip_id))?;
    let mut registry = scip_registry::load(&engine).map_err(|e| e.to_string())?;
    registry
        .register(ActivationRecord {
            scip_id: args.scip_id,
            consensus_version: version,
            activation_height: args.activation_height,
        })
        .map_err(|e| e.to_string())?;
    scip_registry::put(&engine, &registry).map_err(|e| e.to_string())?;
    println!(
        "SCIP-{} activation forced at height {} (regtest devnet only)",
        args.scip_id, args.activation_height
    );
    Ok(())
}

#[cfg(feature = "rpc")]
async fn command_start(args: &DevnetArgs) -> Result<(), String> {
    use strangecoin_api::backend::ChainBackend;
    use strangecoin_api::{JsonRpcServer, RpcServerConfig};
    use strangecoin_storage::StorageEngine;
    use tracing::{error, info};

    if args.explorer_port.is_some() && !cfg!(feature = "explorer") {
        return Err(
            "--explorer-port requires the `explorer` feature (rebuild with --features explorer)"
                .into(),
        );
    }

    if let Some(snapshot) = &args.snapshot {
        crate::devnet_core::fork_from_snapshot(snapshot, &args.data_dir)
            .map_err(|err| err.to_string())?;
    } else {
        std::fs::create_dir_all(&args.data_dir).map_err(|err| err.to_string())?;
        let engine =
            crate::storage::RocksDbEngine::open(&args.data_dir).map_err(|err| err.to_string())?;
        let has_tip = engine
            .get(
                crate::storage::Cf::Meta,
                &crate::storage::meta_key(crate::storage::META_TIP_HEIGHT),
            )
            .map_err(|err| err.to_string())?
            .is_some();
        if has_tip {
            return Err(format!(
                "{} already holds a chain; use a fresh --data-dir or --fork-from-snapshot",
                args.data_dir.display()
            ));
        }
        // BF-S5-013: persist the regtest chain id so the standalone
        // `sc devnet scip activate` CLI can fail-closed on mainnet/testnet DBs.
        engine
            .put(
                crate::storage::Cf::Meta,
                &crate::storage::meta_key(crate::storage::META_CHAIN_ID),
                &crate::storage::codec::encode_u32(DEVNET_CHAIN_ID),
            )
            .map_err(|err| err.to_string())?;
        drop(engine);
    }

    let facade = crate::BlockchainFacade::open_local(&args.data_dir, DEVNET_CHAIN_ID);
    facade.set_allow_grant_blocks(true);
    facade.set_allow_zero_state_root(true);
    facade
        .set_devnet_enabled(true)
        .map_err(|err| err.to_string())?;

    if args.encrypted_mode {
        // S5-core-P04: DEVNET ONLY deterministic key holder (devnet key, not
        // real funds) + forced SCIP-5 activation on the next crafted block.
        let holder = crate::mempool::encrypted::TrustedKeyHolder::from_seed(&[0xE0; 32]);
        facade.set_encrypted_mode(true, Some(Arc::new(holder)));
    }

    if args.snapshot.is_none() {
        crate::devnet_core::prefund_devnet(&facade).map_err(|err| err.to_string())?;
        let accounts = dev_account_addresses().map_err(|err| err.to_string())?;
        info!(
            accounts = accounts.len(),
            each = DEVNET_PREFUND_AMOUNT,
            "devnet pre-funded (DEVNET ONLY — not for real funds)"
        );
    }
    if args.encrypted_mode {
        let activation_height = facade.tip().map(|b| b.index + 1).unwrap_or(1);
        facade
            .force_scip_activation(5, activation_height)
            .map_err(|err| format!("encrypted devnet SCIP-5 activation failed: {err}"))?;
    }
    if args.aa_bundler {
        // DEVNET ONLY: activate the Stage 5 consensus versions in allocation
        // order (3→v2, 4→v3, 5→v4, 6→v5) at small consecutive heights, then
        // install a deterministic bundler key. Mainnet/testnet use signaling.
        let base = facade.tip().map(|b| b.index + 1).unwrap_or(1);
        for id in [3u32, 4, 5, 6] {
            facade
                .force_scip_activation(id, base)
                .map_err(|err| format!("AA devnet SCIP-{id} activation failed: {err}"))?;
        }
        facade.set_aa_mode(true);
        let key = secp256k1::SecretKey::from_slice(&[0xA1; 32])
            .map_err(|err| format!("invalid DEV bundler key: {err}"))?;
        facade.set_bundler_key(Some(key));
    }
    if args.deploy_escrow {
        #[cfg(feature = "vm-wasm")]
        {
            let vault =
                crate::devnet_core::deploy_escrow_vault(&facade).map_err(|err| err.to_string())?;
            println!(
                "EscrowVault deployed at {vault} — set [acp] escrow_contract = \"{vault}\" in config.toml to enable ACP settlement"
            );
            info!(%vault, "EscrowVault deployed on devnet (AI-P08)");
        }
        #[cfg(not(feature = "vm-wasm"))]
        return Err("--deploy-escrow requires the `vm-wasm` feature".into());
    }

    let config = RpcServerConfig {
        http_addr: std::net::SocketAddr::from(([127, 0, 0, 1], args.rpc_port)),
        ws_addr: std::net::SocketAddr::from(([127, 0, 0, 1], args.ws_port)),
        ..Default::default()
    };
    let backend: Arc<crate::BlockchainFacade> = Arc::new(facade);
    let server = JsonRpcServer::new(config, Arc::clone(&backend) as Arc<dyn ChainBackend>);
    let shutdown = Arc::new(AtomicBool::new(false));
    let server_shutdown = Arc::clone(&shutdown);
    let task = tokio::spawn(async move {
        if let Err(err) = server.serve(server_shutdown).await {
            error!(target: "devnet", %err, "devnet RPC server exited");
        }
    });

    // BF-S4-P06: read-only explorer on the same facade. Without an indexer the
    // events endpoint stays honest (`source: "tip-only"`) through UnavailableEventIndex.
    #[cfg(feature = "explorer")]
    if let Some(port) = args.explorer_port {
        use std::net::SocketAddr;

        use strangecoin_api::explorer::ExplorerServer;

        let explorer_config = strangecoin_api::explorer::ExplorerConfig {
            listen_addr: SocketAddr::from(([127, 0, 0, 1], port)),
            ..Default::default()
        };
        explorer_config
            .validate()
            .map_err(|err| format!("invalid explorer listener config: {err}"))?;
        let explorer = ExplorerServer::new_with_events(
            explorer_config,
            Arc::clone(&backend) as Arc<dyn ChainBackend>,
            Arc::new(strangecoin_api::UnavailableEventIndex)
                as Arc<dyn strangecoin_api::EventLogIndex>,
        );
        let explorer_shutdown = Arc::clone(&shutdown);
        tokio::spawn(async move {
            if let Err(err) = explorer.serve(explorer_shutdown).await {
                error!(target: "devnet", %err, "devnet explorer server exited");
            }
        });
    }
    println!(
        "devnet ready (DEVNET ONLY, chain_id {}): http=127.0.0.1:{} ws=127.0.0.1:{}{} data={}",
        DEVNET_CHAIN_ID,
        args.rpc_port,
        args.ws_port,
        args.explorer_port
            .map(|port| format!(" explorer=127.0.0.1:{port}"))
            .unwrap_or_default(),
        args.data_dir.display()
    );

    tokio::signal::ctrl_c()
        .await
        .map_err(|err| format!("devnet shutdown signal failed: {err}"))?;
    shutdown.store(true, Ordering::SeqCst);
    let _ = task.await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| (*part).to_string()).collect()
    }

    #[test]
    fn parse_start_defaults_and_flags() {
        let parsed = parse_args(&args(&["start", "--rpc-port", "9000"])).unwrap();
        assert_eq!(parsed.action, DevnetAction::Start);
        assert_eq!(parsed.rpc_port, 9000);
        assert_eq!(parsed.ws_port, 8546);
        assert_eq!(parsed.data_dir, PathBuf::from("./devnet"));
        assert_eq!(parsed.blocks, 1);
        assert!(!parsed.deploy_escrow);
        assert_eq!(parsed.explorer_port, None);
        let with_vault = parse_args(&args(&["start", "--deploy-escrow"])).unwrap();
        assert!(with_vault.deploy_escrow);
        let with_explorer = parse_args(&args(&["start", "--explorer-port", "18547"])).unwrap();
        assert_eq!(with_explorer.explorer_port, Some(18547));
        // S5-core-P04: opt-in encrypted mempool flag, start-only.
        assert!(!parsed.encrypted_mode);
        let encrypted = parse_args(&args(&["start", "--encrypted"])).unwrap();
        assert!(encrypted.encrypted_mode);
        assert!(parse_args(&args(&["mine", "1", "--encrypted"])).is_err());
        assert!(parse_args(&args(&["start", "--encrypted", "--encrypted"])).is_err());
    }

    #[test]
    fn parse_mine_and_fork_positionals() {
        let mine = parse_args(&args(&["mine", "100"])).unwrap();
        assert_eq!(mine.action, DevnetAction::Mine);
        assert_eq!(mine.blocks, 100);
        let fork = parse_args(&args(&["fork", "snap.scsnap"])).unwrap();
        assert_eq!(fork.action, DevnetAction::Fork);
        assert_eq!(fork.snapshot, Some(PathBuf::from("snap.scsnap")));
    }

    #[test]
    fn parse_rejects_unknown_flags_and_conflicts() {
        assert!(parse_args(&args(&["start", "--bogus"])).is_err());
        assert!(parse_args(&args(&["mine", "0"])).is_err());
        assert!(parse_args(&args(&["mine", "2", "--fork-from-snapshot", "x"])).is_err());
        assert!(parse_args(&args(&["fork", "x", "--fork-from-snapshot", "y"])).is_err());
        assert_eq!(
            parse_args(&args(&["start", "--rpc-port", "1", "--ws-port", "1"]))
                .err()
                .unwrap(),
            "--rpc-port and --ws-port must differ"
        );
        assert!(parse_args(&args(&["start", "--explorer-port", "0"])).is_err());
        assert!(parse_args(&args(&["start", "--rpc-port", "1", "--explorer-port", "1"])).is_err());
        assert!(parse_args(&args(&["mine", "1", "--explorer-port", "2"])).is_err());
    }
}
