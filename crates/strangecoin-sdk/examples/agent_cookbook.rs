//! AI-P05 cookbook — agent identity, funding, a batched transfer and an ACP
//! envelope on a local deterministic regtest chain (DEVNET ONLY).
//!
//! `cargo run -p strangecoin-sdk --example agent_cookbook`

#[allow(dead_code, unused_imports)]
#[path = "../../strangecoin-vm-wasm/examples/batch_executor.rs"]
mod batch_executor;

use strangecoin_core::batch::{self, derive_batch_txid, BatchEntry};
use strangecoin_sdk::devnet_core::{dev_account_address, DEVNET_ONLY_MNEMONIC};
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

    // (b′) Batched transfer (BF-S4-P05): three entries, one outer signature.
    // The WAT is the single source shared with `agent_signAndSubmitBatch`
    // (crates/strangecoin-vm-wasm/examples/batch_executor.rs); the codec is
    // strangecoin_core::batch, not a hand-rolled byte layout.
    let executor = devnet.deploy_wat(&batch_executor::batch_executor_wat())?;
    // (b) spent DEV account 0's whole prefund; top it back up from a different
    // deterministic account so the outer call can attach the batch value.
    let batch_source = devnet.funded_address().to_string();
    devnet.fund_agent_from(1, &batch_source, 100)?;
    let recipients = [
        dev_account_address(1)?,
        dev_account_address(2)?,
        dev_account_address(3)?,
    ];
    let values = [7u64, 11, 13];
    let before: Vec<u64> = recipients
        .iter()
        .map(|addr| devnet.facade().get_balance(addr))
        .collect();
    let entries: Vec<BatchEntry> = recipients
        .iter()
        .zip(values)
        .map(|(to, value)| BatchEntry {
            to: to.clone(),
            value,
            data: Vec::new(),
        })
        .collect();
    let total: u64 = values.iter().sum();
    let calldata = batch::encode_execute(&entries)?;
    let outer = devnet.submit_call(&executor, calldata, total)?;
    for (index, (addr, value)) in recipients.iter().zip(values).enumerate() {
        let balance = devnet.facade().get_balance(addr);
        assert_eq!(balance, before[index] + value, "batch entry must land");
        let txid = derive_batch_txid(&outer, index as u32);
        println!(
            "batch[{}]: 0x{} -> {} +{}",
            index,
            hex::encode(txid),
            addr,
            value
        );
    }
    println!("batch outer: 0x{}", hex::encode(outer));

    // (c) Multi-agent ACP message built by the SDK (settlement lives in the
    //     node handler with a chain-backed adapter in tests/agents_three_party.rs).
    let acp = AcpClient::from_wallet(&wallet)?;
    let message = acp.negotiate(acp.id(), 1, serde_json::json!({"task": "read"}), None)?;
    println!("acp envelope: {} bytes", message.encode_wire().len());

    eprintln!("DEVNET ONLY — no faucet process, no operator key, no wall clock");
    Ok(())
}
