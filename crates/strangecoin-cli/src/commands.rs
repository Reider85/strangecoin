use std::path::{Path, PathBuf};
use std::process::Command;

use strangecoin_sdk::{ContractFactory, Devnet, RpcClient, Wallet};
use strangecoin_wallet::HdKeystore;

use crate::{config, template};

pub async fn run(args: &[String]) -> Result<u8, String> {
    match args.first().map(String::as_str) {
        Some("new") => command_new(args),
        Some("test") => command_test(args),
        Some("deploy") => command_deploy(args).await,
        Some("verify") => command_verify(args).await,
        Some("fuzz") => command_fuzz(args),
        // AI-P05: `cargo strangecoin agent devnet --agents N --fund 1000SC`.
        Some("agent") => crate::agent_devnet::run(args).await,
        _ => {
            print_help();
            Ok(0)
        }
    }
}

fn print_help() {
    println!("cargo strangecoin <command> [options]");
    println!("  new <name> [path]          scaffold a contract project");
    println!("  new <name> --account [path] scaffold an AA account contract (ADR-0041)");
    println!("  test [path]                deploy and call in an in-process regtest devnet");
    println!("  deploy <network>           sign and submit a contract deploy via JSON-RPC");
    println!("  verify <address>           compare on-chain code with the local build");
    println!("  fuzz <target> [--soak]     run cargo-fuzz or the deterministic soak harness");
    println!("  agent devnet [--nodes N | --single] [--agents M] [--fund SC] [--out <path>]");
    println!(
        "                             one-command regtest agent devnet + funding + ACP bootstrap"
    );
    println!("options: --rpc <host:port> --ws <host:port> --config <path>");
    println!("         --keystore <path> --password-env <name> --code <path>");
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|value| value == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn chain_id_from(value: u64) -> Result<u32, String> {
    u32::try_from(value).map_err(|_| format!("chain id {value} does not fit u32"))
}

fn command_new(args: &[String]) -> Result<u8, String> {
    let account = args.iter().any(|arg| arg == "--account");
    let positional: Vec<&String> = args
        .iter()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .collect();
    let name = positional
        .first()
        .ok_or("usage: cargo strangecoin new <name> [--account] [path]")?;
    let destination = positional
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let root = if account {
        template::scaffold_account(name, &destination)?
    } else {
        template::scaffold(name, &destination)?
    };
    println!("created {}", root.display());
    Ok(0)
}

fn command_test(args: &[String]) -> Result<u8, String> {
    let project = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let wat_path = project.join("contract.wat");
    let wat = std::fs::read_to_string(&wat_path)
        .map_err(|err| format!("cannot read {}: {err}", wat_path.display()))?;
    let mut devnet = Devnet::new().map_err(|err| err.to_string())?;
    let before = devnet.tip_height();
    let result = devnet
        .run(&wat, Vec::new())
        .map_err(|err| err.to_string())?;
    let after = devnet.tip_height();
    if !result.success {
        return Err("contract execution reverted".into());
    }
    println!("contract: {}", result.contract_address);
    println!("height: {before} -> {after}");
    println!("gas: {}", result.gas_used);
    println!("return: {}", hex::encode(&result.return_data));
    Ok(0)
}

async fn command_deploy(args: &[String]) -> Result<u8, String> {
    let network = args
        .get(1)
        .ok_or("usage: cargo strangecoin deploy <network> [--rpc host:port] [--ws host:port]")?;
    let endpoints = config::resolve(
        network,
        flag(args, "--config").as_deref(),
        flag(args, "--rpc").as_deref(),
        flag(args, "--ws").as_deref(),
    )?;
    let client = RpcClient::new(endpoints.http, endpoints.ws);
    let chain_id = chain_id_from(client.chain_id().await.map_err(|err| err.to_string())?)?;
    let keystore = find_keystore(flag(args, "--keystore").as_deref())?;
    let password_name =
        flag(args, "--password-env").unwrap_or_else(|| "STRANGECOIN_WALLET_PASSWORD".to_string());
    let password =
        std::env::var(&password_name).map_err(|_| format!("{password_name} is not set"))?;
    let wallet = Wallet::load(&password, &keystore, chain_id).map_err(|err| err.to_string())?;
    let from = wallet.address().map_err(|err| err.to_string())?;
    let code = load_code(flag(args, "--code").as_deref())?;
    let nonce = client
        .get_transaction_count(&from, "latest")
        .await
        .map_err(|err| err.to_string())?
        + 1;
    let factory = ContractFactory::new(&client, chain_id);
    let deployed = factory
        .deploy(
            &wallet,
            &from,
            code,
            Vec::new(),
            Vec::new(),
            0,
            1_000_000,
            nonce,
        )
        .await
        .map_err(|err| err.to_string())?;
    println!("txid: 0x{}", hex::encode(deployed.txid));
    println!("contract: {}", deployed.contract_address);
    Ok(0)
}

async fn command_verify(args: &[String]) -> Result<u8, String> {
    let address = args
        .get(1)
        .ok_or("usage: cargo strangecoin verify <address> [--rpc host:port] [--code path]")?;
    let network = flag(args, "--network").unwrap_or_else(|| "devnet".to_string());
    let endpoints = config::resolve(
        &network,
        flag(args, "--config").as_deref(),
        flag(args, "--rpc").as_deref(),
        flag(args, "--ws").as_deref(),
    )?;
    let client = RpcClient::new(endpoints.http, endpoints.ws);
    let chain_id = chain_id_from(client.chain_id().await.map_err(|err| err.to_string())?)?;
    let code = load_code(flag(args, "--code").as_deref())?;
    let factory = ContractFactory::new(&client, chain_id);
    let report = factory
        .verify(address, &code)
        .await
        .map_err(|err| err.to_string())?;
    println!("address: {}", report.address);
    println!("local:   0x{}", hex::encode(report.local_hash));
    println!("onchain: 0x{}", hex::encode(report.onchain_hash));
    if report.matched {
        println!("result: match");
        Ok(0)
    } else {
        println!("result: mismatch");
        Ok(2)
    }
}

fn command_fuzz(args: &[String]) -> Result<u8, String> {
    let target = args
        .get(1)
        .ok_or("usage: cargo strangecoin fuzz <target> [--soak]")?;
    if args.iter().any(|value| value == "--soak") {
        return soak(target);
    }
    let available = Command::new("cargo")
        .args(["fuzz", "--version"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    if !available {
        println!("cargo-fuzz is not installed on this host");
        println!("run `cargo strangecoin fuzz {target} --soak` for the deterministic soak harness");
        return Ok(3);
    }
    let status = Command::new("cargo")
        .args(["fuzz", "run", target, "--", "-runs=10000"])
        .status()
        .map_err(|err| format!("cannot launch cargo-fuzz: {err}"))?;
    Ok(status.code().unwrap_or(1) as u8)
}

fn soak(target: &str) -> Result<u8, String> {
    if target != "counter_get" {
        return Err(format!(
            "unknown soak target `{target}`: expected `counter_get`"
        ));
    }
    let document = strangecoin_sdk::contract_abi! {
        name = "Counter";
        fn increment(by: strangecoin_core::abi::AbiType::Uint(64)) -> (strangecoin_core::abi::AbiType::Uint(64)) [nonpayable];
        fn get() -> (strangecoin_core::abi::AbiType::Uint(64)) [view];
    };
    let patterns: Vec<Vec<u8>> = vec![
        Vec::new(),
        vec![0u8; 32],
        vec![0xffu8; 32],
        vec![0, 0, 0, 1],
    ];
    let mut accepted = 0usize;
    for pattern in &patterns {
        if strangecoin_sdk::abi::decode_output(&document, "get", pattern).is_ok() {
            accepted += 1;
        }
    }
    println!("soak target: {target}");
    println!("cases: {}", patterns.len());
    println!("accepted: {accepted}");
    println!("rejected: {}", patterns.len() - accepted);
    Ok(0)
}

fn find_keystore(explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        return Ok(PathBuf::from(path));
    }
    let mut files =
        HdKeystore::list(Path::new(".")).map_err(|err| format!("cannot list keystores: {err}"))?;
    files.sort();
    files
        .into_iter()
        .next()
        .ok_or_else(|| "no HD keystore found in ./keystore; pass --keystore <path>".into())
}

fn load_code(explicit: Option<&str>) -> Result<Vec<u8>, String> {
    let path = explicit
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("contract.wat"));
    std::fs::read(&path).map_err(|err| format!("cannot read {}: {err}", path.display()))
}
