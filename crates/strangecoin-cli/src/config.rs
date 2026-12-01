use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoints {
    pub http: SocketAddr,
    pub ws: SocketAddr,
}

#[derive(Debug, Deserialize, Default)]
struct NetworkEntry {
    rpc: Option<String>,
    ws: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RootConfig {
    networks: HashMap<String, NetworkEntry>,
}

pub fn resolve(
    network: &str,
    config_path: Option<&str>,
    rpc_override: Option<&str>,
    ws_override: Option<&str>,
) -> Result<Endpoints, String> {
    let mut rpc = rpc_override.map(str::to_string);
    let mut ws = ws_override.map(str::to_string);
    if rpc.is_none() || ws.is_none() {
        let path = config_path.unwrap_or("config.toml");
        if Path::new(path).exists() {
            let text = std::fs::read_to_string(path)
                .map_err(|err| format!("cannot read {path}: {err}"))?;
            let config: RootConfig =
                toml::from_str(&text).map_err(|err| format!("cannot parse {path}: {err}"))?;
            if let Some(entry) = config.networks.get(network) {
                if rpc.is_none() {
                    rpc = entry.rpc.clone();
                }
                if ws.is_none() {
                    ws = entry.ws.clone();
                }
            }
        }
    }
    if rpc.is_none() && network == "devnet" {
        rpc = Some("127.0.0.1:8545".to_string());
    }
    if ws.is_none() && network == "devnet" {
        ws = Some("127.0.0.1:8546".to_string());
    }
    let rpc = rpc.ok_or_else(|| {
        format!("network `{network}` has no rpc address in config.toml; pass --rpc <host:port>")
    })?;
    let ws = ws.ok_or_else(|| {
        format!("network `{network}` has no ws address in config.toml; pass --ws <host:port>")
    })?;
    Ok(Endpoints {
        http: parse_addr(&rpc)?,
        ws: parse_addr(&ws)?,
    })
}

fn parse_addr(value: &str) -> Result<SocketAddr, String> {
    if let Ok(address) = value.parse::<SocketAddr>() {
        return Ok(address);
    }
    if let Ok(port) = value.parse::<u16>() {
        return Ok(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    Err(format!(
        "invalid address `{value}`: expected host:port or port"
    ))
}
