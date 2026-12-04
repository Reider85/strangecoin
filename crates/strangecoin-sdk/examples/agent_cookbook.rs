//! AI-P05 cookbook — agent identity, funding and ACP envelope on a local
//! deterministic regtest chain (DEVNET ONLY).
//!
//! `cargo run -p strangecoin-sdk --example agent_cookbook`

use strangecoin_sdk::devnet_core::DEVNET_ONLY_MNEMONIC;
use strangecoin_sdk::{AcpClient, AgentWallet, Devnet};
use strangecoin_wallet::{Language, Mnemonic};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mnemonic = Mnemonic::from_phrase(DEVNET_ONLY_MNEMONIC, Language::English)?;
    let mut devnet = Devnet::new()?;
    let keystore_dir = tempfile::tempdir()?;

    // (a) Agent identity: HD sub-agent root + rotating session key.
    let mut wallet = AgentWallet::new(
        &mnemonic,
        "",
        "devnet-only",
        keystore_dir.path(),
        "agent-0",
        devnet.chain_id(),
    )?;
    let session_id = wallet.rotate_session();
    println!("agent: {} {}", wallet.info()?.address, session_id);
    println!("session: {}", wallet.session_address(&session_id)?);

    // (b) Sponsored tx is a Stage 5 stub; the honest Stage 4 path is a direct
    //     on-chain transfer funded by the deterministic DEV account.
    let txid = devnet.fund_agent(&wallet.address()?, 1000)?;
    println!("funded: 0x{}", hex::encode(txid));

    // (c) Multi-agent ACP message built by the SDK (settlement lives in the
    //     node handler with a chain-backed adapter in tests/agents_three_party.rs).
    let acp = AcpClient::from_wallet(&wallet)?;
    let message = acp.negotiate(acp.id(), 1, serde_json::json!({"task": "read"}), None)?;
    println!("acp envelope: {} bytes", message.encode_wire().len());

    eprintln!("DEVNET ONLY — no faucet process, no operator key, no wall clock");
    Ok(())
}
