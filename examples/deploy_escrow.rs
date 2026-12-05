//! AI-P08: deploy the real EscrowVault on an existing devnet/regtest chain.
//!
//! ```text
//! cargo run --example deploy_escrow -- --data-dir ./devnet
//! ```
//!
//! Uses the deterministic DEV deployer account and a crafted block (0-based
//! create nonce). Prints the derived contract address; no config file is
//! modified — set `[acp] escrow_contract` in config.toml yourself.

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let mut data_dir = PathBuf::from("./devnet");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = PathBuf::from(args.next().expect("--data-dir needs a path"));
            }
            other => panic!("unknown argument `{other}` (expected --data-dir <path>)"),
        }
    }
    let facade = strangecoin::BlockchainFacade::open_local(
        &data_dir,
        strangecoin::devnet_core::DEVNET_CHAIN_ID,
    );
    facade.set_allow_grant_blocks(true);
    facade.set_allow_zero_state_root(true);
    let vault = strangecoin::devnet_core::deploy_escrow_vault(&facade)
        .expect("EscrowVault deployment failed");
    println!("EscrowVault deployed at {vault}");
}
