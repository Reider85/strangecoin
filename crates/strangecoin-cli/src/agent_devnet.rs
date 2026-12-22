//! AI-P05 / S5-acp-P02: `cargo strangecoin agent devnet` — one command that
//! starts a deterministic regtest agent devnet, funds N agent wallets from the
//! DEV account and prints the ACP bootstrap records as JSONL.
//!
//! Two modes (ADR-0028 Amendment H):
//! - `--single` (also the no-flag default): one in-process regtest chain with
//!   N agent identities, byte-identical to the AI-P05 behavior.
//! - `--nodes N` (N >= 2): N real nodes in one process with a Noise P2P mesh,
//!   commitment-verified snapshot bootstrap, a dedicated funding node and
//!   relay-capable peers. Stays alive until Ctrl-C.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use serde::Serialize;
use strangecoin::devnet_multi::{MultiNodeDevnet, MultiNodeDevnetConfig};
use strangecoin_sdk::devnet_core::{
    DEVNET_ONLY_MNEMONIC, DEVNET_PREFUND_ACCOUNTS, DEVNET_PREFUND_AMOUNT,
};
use strangecoin_sdk::{AcpClient, Devnet};
use strangecoin_wallet::{derive_secret_key, encode_address, DerivationPath, Language, Mnemonic};

/// One full-size funding per deterministic DEV account (10 × 1000 raw units).
const MAX_AGENTS: usize = DEVNET_PREFUND_ACCOUNTS;
const MAX_NODES: u64 = DEVNET_PREFUND_ACCOUNTS as u64;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct AgentRecord {
    index: usize,
    agent_id: String,
    address: String,
    acp_agent_id: String,
    txid: String,
}

pub async fn run(args: &[String]) -> Result<u8, String> {
    if args.get(1).map(String::as_str) != Some("devnet") {
        return Err(
            "usage: cargo strangecoin agent devnet [--nodes N | --single] [--agents M] [--fund SC] [--out path]"
                .into(),
        );
    }
    reject_unknown_flags(args)?;
    let nodes = parse_unsigned(args, "--nodes", 1, 1, MAX_NODES)?;
    let single = args.iter().any(|value| value == "--single");
    if single && nodes > 1 {
        return Err("--single cannot be combined with --nodes > 1".into());
    }
    let agents = parse_unsigned(args, "--agents", 5, 1, MAX_AGENTS as u64)?;
    let fund = parse_unsigned(
        args,
        "--fund",
        DEVNET_PREFUND_AMOUNT,
        1,
        DEVNET_PREFUND_AMOUNT,
    )?;
    let out = flag(args, "--out").map(PathBuf::from);

    if nodes >= 2 {
        let devnet = MultiNodeDevnet::start(MultiNodeDevnetConfig {
            nodes: nodes as u32,
            agents: agents as u32,
            fund,
            ..MultiNodeDevnetConfig::default()
        })
        .await?;
        write_jsonl(out, &devnet.records)?;
        eprintln!(
            "DEVNET ONLY: {} real Noise P2P nodes (base p2p 19081, rpc 18545), \
             {} funded agents x {} SC, EscrowVault {}, ACP relay enabled; press Ctrl-C to stop",
            devnet.node_count(),
            devnet.records.len(),
            fund,
            devnet.escrow_vault
        );
        tokio::signal::ctrl_c()
            .await
            .map_err(|err| format!("cannot listen for Ctrl-C: {err}"))?;
        return Ok(0);
    }

    let records = single_devnet_records(agents as usize, fund)?;
    write_jsonl(out, &records)?;
    eprintln!(
        "DEVNET ONLY: 1 in-process regtest chain, {} funded agents x {} SC, \
         {} ACP identities bootstrapped (use --nodes N for a multi-node P2P devnet)",
        records.len(),
        fund,
        records.len()
    );
    Ok(0)
}

fn single_devnet_records(agents: usize, fund: u64) -> Result<Vec<AgentRecord>, String> {
    let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English)
        .map_err(|err| format!("bad DEVNET ONLY mnemonic: {err}"))?;
    let seed = mnemonic.to_seed("");
    let mut devnet = Devnet::new().map_err(|err| err.to_string())?;
    let chain_id = devnet.chain_id();

    let mut records = Vec::with_capacity(agents);
    for index in 0..agents {
        let agent_id = format!("agent-{index}");
        let path =
            DerivationPath::agent_root(&agent_id).map_err(|err| format!("agent HD path: {err}"))?;
        let secret = derive_secret_key(&seed, &path).map_err(|err| format!("agent key: {err}"))?;
        let address =
            encode_address(&secret, chain_id).map_err(|err| format!("agent address: {err}"))?;
        let acp = AcpClient::new(secret).map_err(|err| err.to_string())?;
        let txid = devnet
            .fund_agent_from(index as u32, &address, fund)
            .map_err(|err| err.to_string())?;
        records.push(AgentRecord {
            index,
            agent_id,
            address,
            acp_agent_id: acp.hex_id(),
            txid: hex::encode(txid),
        });
    }
    Ok(records)
}

fn write_jsonl<T: Serialize>(out: Option<PathBuf>, records: &[T]) -> Result<(), String> {
    let mut writer: Box<dyn Write> = match out {
        Some(path) => {
            Box::new(BufWriter::new(File::create(&path).map_err(|err| {
                format!("cannot create {}: {err}", path.display())
            })?))
        }
        None => Box::new(std::io::stdout()),
    };
    for record in records {
        writeln!(writer, "{}", serde_json::to_string(record).unwrap())
            .map_err(|err| format!("cannot write agent record: {err}"))?;
    }
    writer
        .flush()
        .map_err(|err| format!("cannot flush agent records: {err}"))?;
    Ok(())
}

fn reject_unknown_flags(args: &[String]) -> Result<(), String> {
    for arg in &args[2..] {
        if let Some(name) = arg.strip_prefix("--") {
            let name = name.split('=').next().unwrap_or(name);
            if !matches!(name, "agents" | "fund" | "out" | "nodes" | "single") {
                return Err(format!("unknown agent devnet flag `--{name}`"));
            }
        }
    }
    Ok(())
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|value| value == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn parse_unsigned(
    args: &[String],
    name: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, String> {
    let Some(value) = flag(args, name) else {
        return Ok(default);
    };
    let parsed = value
        .trim_end_matches("SC")
        .parse::<u64>()
        .map_err(|_| format!("invalid `{name}` value `{value}`"))?;
    if parsed < min || parsed > max {
        return Err(format!("`{name}` must be {min}..={max}, got {parsed}"));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_command_emits_three_byte_identical_agent_records() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("agents-1.jsonl");
        let second = dir.path().join("agents-2.jsonl");
        for out in [&first, &second] {
            let args: Vec<String> = [
                "agent",
                "devnet",
                "--agents",
                "3",
                "--fund",
                "1000SC",
                "--out",
                out.to_str().unwrap(),
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            assert_eq!(run(&args).await.unwrap(), 0);
        }
        let a = std::fs::read_to_string(&first).unwrap();
        assert_eq!(a, std::fs::read_to_string(&second).unwrap());
        let records: Vec<serde_json::Value> = a
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0]["agent_id"], "agent-0");
        assert_eq!(records[2]["agent_id"], "agent-2");
        assert!(records[0]["address"].as_str().unwrap().starts_with("rsc1"));
        assert_eq!(records[0]["acp_agent_id"].as_str().unwrap().len(), 66);
        assert_eq!(records[0]["txid"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn parses_agent_devnet_flags() {
        let args: Vec<String> = ["devnet", "--agents", "5", "--fund", "1000SC"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(parse_unsigned(&args, "--agents", 5, 1, 100).unwrap(), 5);
        assert_eq!(
            parse_unsigned(&args, "--fund", 1000, 1, u64::MAX).unwrap(),
            1000
        );
        assert_eq!(parse_unsigned(&args, "--missing", 7, 1, 10).unwrap(), 7);
        assert!(parse_unsigned(&args, "--agents", 5, 1, 3).is_err());
    }

    #[test]
    fn parses_multi_node_flags_and_rejects_unknown() {
        let args: Vec<String> = [
            "agent", "devnet", "--nodes", "3", "--agents", "4", "--single",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            parse_unsigned(&args, "--nodes", 1, 1, MAX_NODES).unwrap(),
            3
        );
        assert!(args.iter().any(|v| v == "--single"));
        assert!(reject_unknown_flags(&args).is_ok());
        let bad: Vec<String> = ["agent", "devnet", "--noodles", "3"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(reject_unknown_flags(&bad).is_err());
    }
}
