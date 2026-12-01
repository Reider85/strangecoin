mod common;

use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_sdk::{ContractFactory, RpcClient, SdkError, Wallet};
use strangecoin_wallet::{Language, Mnemonic};

const PASSWORD: &str = "sdk-e2e-password";
const PATH: &str = "m/44'/1234'/0'/0/0";

struct NodeGuard(Child);

impl Drop for NodeGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for_rpc(port: u16) {
    for _ in 0..200 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("RPC listener on {port} never became ready");
}

#[test]
fn sdk_signs_deploys_and_replays_against_the_real_node() {
    let dir = common::TestDir::new("sdk_e2e");
    let data_dir = dir.path().join("data");
    let chain_dir = dir.path().join("chain");
    let http_port = common::random_port();
    let mut ws_port = common::random_port();
    while ws_port == http_port {
        ws_port = common::random_port();
    }
    let p2p_port = common::random_port();

    let mnemonic = Mnemonic::generate(Language::English, 12).unwrap();
    let wallet = Wallet::new(&mnemonic, "", PASSWORD, &data_dir, PATH, CHAIN_ID_REGTEST).unwrap();
    let sender = wallet.address().unwrap();

    let mut config = strangecoin::config::Config {
        network_id: CHAIN_ID_REGTEST,
        data_dir: data_dir.clone(),
        allow_grant_blocks: true,
        ..Default::default()
    };
    config.network.listen_addr = format!("127.0.0.1:{p2p_port}").parse().unwrap();
    config.network.seeds = vec![];
    config.storage.path = chain_dir.clone();
    config.rpc.enabled = true;
    config.rpc.http_port = http_port;
    config.rpc.ws_port = ws_port;
    let config_path = dir.path().join("config.toml");
    std::fs::write(&config_path, toml::to_string_pretty(&config).unwrap()).unwrap();

    {
        let chain = common::create_test_blockchain(&chain_dir);
        assert!(chain
            .grant_initial_balance_to_first_wallet(&sender)
            .unwrap());
        chain.save_state();
    }

    let node = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(["--config", config_path.to_str().unwrap(), "--headless"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("node subprocess");
    let node = NodeGuard(node);
    wait_for_rpc(http_port);

    let client = RpcClient::new(
        SocketAddr::from(([127, 0, 0, 1], http_port)),
        SocketAddr::from(([127, 0, 0, 1], ws_port)),
    );
    assert_eq!(
        tokio_runtime().block_on(client.chain_id()).unwrap(),
        CHAIN_ID_REGTEST as u64
    );
    assert!(
        tokio_runtime()
            .block_on(client.get_balance(&sender, "latest"))
            .unwrap()
            > 0
    );

    let factory = ContractFactory::new(&client, CHAIN_ID_REGTEST);
    let wat = include_str!("../templates/contract/contract.wat");
    let deployed = tokio_runtime()
        .block_on(factory.deploy(
            &wallet,
            &sender,
            wat.as_bytes().to_vec(),
            Vec::new(),
            Vec::new(),
            0,
            1_000_000,
            1,
        ))
        .unwrap();

    let mempool = tokio_runtime().block_on(client.sc_get_mempool()).unwrap();
    let txid_hex = format!("0x{}", hex::encode(deployed.txid));
    assert!(
        mempool.iter().any(|tx| tx["hash"] == txid_hex),
        "deployed tx must reach the mempool: {mempool:?}"
    );

    let mut replay_tx = strangecoin_core::Transaction::create(
        &sender,
        wat.as_bytes().to_vec(),
        Vec::new(),
        0,
        1,
        CHAIN_ID_REGTEST,
    );
    wallet.sign(&mut replay_tx).unwrap();
    let replay_raw = format!(
        "0x{}",
        hex::encode(strangecoin_core::serialize::serialize_transaction_signed(
            &replay_tx
        ))
    );
    let replay = tokio_runtime().block_on(client.send_raw_transaction(&replay_raw));
    assert!(matches!(replay, Err(SdkError::Rpc { code: -32042, .. })));

    drop(node);
}

fn tokio_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}
