//! S4-core-P06: testnet faucet ops service (ADR-0028 agent funding).
//!
//! Wall-clock is confined to the ops layer: the limiter clock is injected at
//! startup, and the consensus/VM path never sees it. All keys/secrets are
//! read from environment variables named in the standalone faucet config.

pub mod agent;
pub mod api;
pub mod captcha;
pub mod client_ip;
pub mod config;
pub mod error;
pub mod hot_wallet;
pub mod http;
pub mod ledger;
pub mod paymaster;
pub mod rate_limit;

pub use agent::{fund_agents, AgentFunding, AgentFundingOptions};
pub use api::{router, FaucetState, FundRequest};
pub use captcha::Captcha;
pub use config::FaucetConfig;
pub use error::FaucetError;
pub use hot_wallet::HotWallet;
pub use ledger::Ledger;
pub use paymaster::{fund_paymaster, PaymasterFunding, PaymasterFundingOptions};
pub use rate_limit::{FaucetLimiter, LimitVerdict};

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::net::TcpListener;
use tracing::{info, warn};

pub fn system_clock() -> Arc<dyn Fn() -> u64 + Send + Sync> {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    })
}

fn flag<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, FaucetError> {
    let mut found = None;
    let mut index = 0;
    while index < args.len() {
        if args[index] == name {
            if found.is_some() {
                return Err(FaucetError::Config(format!("duplicate flag `{name}`")));
            }
            index += 1;
            found = args.get(index).map(String::as_str);
            if found.is_none() {
                return Err(FaucetError::Config(format!("missing value for `{name}`")));
            }
        }
        index += 1;
    }
    Ok(found)
}

fn require_flag<'a>(args: &'a [String], name: &str) -> Result<&'a str, FaucetError> {
    flag(args, name)?.ok_or_else(|| FaucetError::Config(format!("`{name}` is required")))
}

fn check_flags(args: &[String], allowed: &[&str]) -> Result<(), FaucetError> {
    for arg in args {
        if !arg.starts_with("--") {
            continue;
        }
        let name = arg.split('=').next().unwrap_or(arg);
        if !allowed.contains(&name) {
            return Err(FaucetError::Config(format!("unknown faucet flag `{name}`")));
        }
    }
    Ok(())
}

fn env_secret(name: &str) -> Result<String, FaucetError> {
    std::env::var(name)
        .map_err(|_| FaucetError::Config(format!("required secret env var {name} is not set")))
}

pub fn usage() {
    eprintln!("strangecoin faucet — testnet/devnet token dispenser");
    eprintln!("  faucet init-wallet --config <path> [--mnemonic-env NAME]");
    eprintln!("  faucet serve --config <path>");
    eprintln!("  faucet fund-agent --config <path> --count N [--agents-dir DIR] [--amount N]");
    eprintln!(
        "  faucet fund-paymaster --config <path> --agent <address> --amount <N> [--paymaster <address>]"
    );
}

pub async fn run(args: &[String]) -> Result<(), FaucetError> {
    match args.first().map(String::as_str) {
        Some("init-wallet") => init_wallet(args),
        Some("serve") => serve(args).await,
        Some("fund-agent") => fund_agent(args).await,
        Some("fund-paymaster") => fund_paymaster_cmd(args).await,
        Some("--help") | Some("-h") | None => {
            usage();
            Ok(())
        }
        Some(other) => Err(FaucetError::Config(format!(
            "unknown faucet command `{other}` (use --help)"
        ))),
    }
}

fn init_wallet(args: &[String]) -> Result<(), FaucetError> {
    check_flags(args, &["--config", "--mnemonic-env"])?;
    let config = FaucetConfig::load(std::path::Path::new(require_flag(args, "--config")?))?;
    let password = env_secret(&config.password_env)?;
    let mnemonic_env = flag(args, "--mnemonic-env")?
        .map(str::to_string)
        .unwrap_or_else(|| config.mnemonic_env.clone());
    let phrase = env_secret(&mnemonic_env)?;
    let (wallet, path) = HotWallet::init(&config, &password, &phrase)?;
    eprintln!(
        "hot wallet created at {} (address {}, chain_id {})",
        path.display(),
        wallet.address()?,
        config.chain_id
    );
    Ok(())
}

async fn serve(args: &[String]) -> Result<(), FaucetError> {
    check_flags(args, &["--config"])?;
    let config = FaucetConfig::load(std::path::Path::new(require_flag(args, "--config")?))?;
    let password = env_secret(&config.password_env)?;
    let (wallet, _) = HotWallet::load(&config, &password)?;
    let captcha = Captcha::from_config(&config)?;
    std::fs::create_dir_all(&config.state_path)?;
    let limiter = Arc::new(FaucetLimiter::open(
        config.state_path.join("rate_limit"),
        system_clock(),
        config.requests_per_ip_per_day,
        config.requests_per_address_per_day,
    )?);
    let state = FaucetState::new(
        config.clone(),
        Ledger::rpc(config.rpc_addr()?),
        wallet,
        limiter,
        captcha,
    );
    #[cfg(feature = "metrics")]
    let state = state.with_metrics(Arc::new(crate::metrics::Metrics::new()));
    let state = Arc::new(state);
    let listener = TcpListener::bind(config.listen()?).await?;
    info!(target: "faucet", addr = %listener.local_addr()?, chain_id = config.chain_id, "faucet listening");
    if config.chain_id == strangecoin_core::consensus::CHAIN_ID_REGTEST {
        warn!("faucet is on regtest/devnet — DEVNET-ONLY funds");
    }
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

async fn fund_agent(args: &[String]) -> Result<(), FaucetError> {
    check_flags(args, &["--config", "--count", "--agents-dir", "--amount"])?;
    let config = FaucetConfig::load(std::path::Path::new(require_flag(args, "--config")?))?;
    let count_text = require_flag(args, "--count")?;
    let count: usize = count_text
        .parse()
        .map_err(|_| FaucetError::Config(format!("bad --count: {count_text}")))?;
    let amount = match flag(args, "--amount")? {
        Some(text) => text
            .parse::<u64>()
            .map_err(|_| FaucetError::Config(format!("bad --amount: {text}")))?,
        None => config.amount_per_request,
    };
    let agents_dir = match flag(args, "--agents-dir")? {
        Some(path) => PathBuf::from(path),
        None => config.agent_keystore_dir.clone(),
    };
    let password = env_secret(&config.password_env)?;
    let agent_phrase = env_secret(&config.agent_mnemonic_env)?;
    let (wallet, _) = HotWallet::load(&config, &password)?;
    let ledger = Ledger::rpc(config.rpc_addr()?);
    let funded = fund_agents(AgentFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        password: &password,
        agent_mnemonic_phrase: &agent_phrase,
        count,
        agents_dir: &agents_dir,
        amount,
    })
    .await?;
    for record in funded {
        println!("{}", serde_json::to_string(&record)?);
    }
    Ok(())
}

/// S5-core-P06 (ADR-0032): `faucet fund-paymaster`. Strict flag allowlist,
/// config-load fail-closed (testnet/regtest only), secrets from env only.
async fn fund_paymaster_cmd(args: &[String]) -> Result<(), FaucetError> {
    check_flags(args, &["--config", "--agent", "--amount", "--paymaster"])?;
    let config = FaucetConfig::load(std::path::Path::new(require_flag(args, "--config")?))?;
    let agent = require_flag(args, "--agent")?.to_string();
    let amount = match flag(args, "--amount")? {
        Some(text) => text
            .parse::<u64>()
            .map_err(|_| FaucetError::Config(format!("bad --amount: {text}")))?,
        None => config.paymaster_deposit_amount,
    };
    let paymaster = flag(args, "--paymaster")?
        .map(str::to_string)
        .unwrap_or_else(|| config.paymaster_address.clone());
    let password = env_secret(&config.password_env)?;
    let (wallet, _) = HotWallet::load(&config, &password)?;
    let ledger = Ledger::rpc(config.rpc_addr()?);
    let record = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        agent: &agent,
        paymaster: &paymaster,
        amount,
    })
    .await?;
    println!("{}", serde_json::to_string(&record)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_flags_are_strict() {
        let args: Vec<String> = ["--config", "a.toml", "--count", "3"]
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        assert_eq!(flag(&args, "--config").unwrap(), Some("a.toml"));
        assert!(check_flags(&args, &["--config", "--count"]).is_ok());
        assert!(check_flags(&args, &["--config"]).is_err());

        let duplicates: Vec<String> = ["--config", "a", "--config", "b"]
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        assert!(flag(&duplicates, "--config").is_err());
    }

    #[test]
    fn fund_paymaster_flags_use_a_strict_allowlist() {
        let args: Vec<String> = [
            "--config",
            "f.toml",
            "--agent",
            "rsc1agent",
            "--amount",
            "1000",
            "--paymaster",
            "rsc1paymaster",
        ]
        .iter()
        .map(|value| (*value).to_string())
        .collect();
        let allowed = ["--config", "--agent", "--amount", "--paymaster"];
        assert!(check_flags(&args, &allowed).is_ok());
        assert_eq!(require_flag(&args, "--agent").unwrap(), "rsc1agent");

        let mut unknown = args;
        unknown.push("--node-key".to_string());
        unknown.push("/etc/node.pem".to_string());
        assert!(check_flags(&unknown, &allowed).is_err());
    }

    #[test]
    fn system_clock_is_monotonic_in_seconds() {
        let first = system_clock()();
        let second = system_clock()();
        assert!(second >= first);
    }
}
