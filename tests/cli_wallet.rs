mod common;

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::str::FromStr;
use std::time::Duration;
use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::serialize::{serialize_transaction_signed, txid};
use strangecoin_core::Transaction;
use strangecoin_wallet::mnemonic::{Language, Mnemonic};
use strangecoin_wallet::{derive_secret_key, DerivationPath};

const PASSWORD: &str = "cli-e2e-password";
const PATH: &str = "m/44'/1234'/0'/0/0";

fn wallet(args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(args)
        .env("STRANGECOIN_WALLET_PASSWORD", PASSWORD)
        .output()
        .expect("strangecoin CLI must run");
    assert!(
        output.status.success(),
        "wallet command failed: {}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8(output.stdout).expect("utf-8 CLI output")
}

fn post_rpc(port: u16, body: &Value) -> Value {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("RPC listener");
    let payload = body.to_string();
    let request = format!(
        "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes()).expect("write request");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read response");
    let separator = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("HTTP header terminator");
    serde_json::from_slice(&response[separator + 4..]).expect("JSON-RPC response")
}

fn wait_for_rpc(port: u16) {
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("RPC server on port {port} did not start");
}

#[test]
fn cli_sign_is_accepted_by_eth_send_raw_transaction() {
    let dir = common::TestDir::new("cli_wallet_e2e");
    let data_dir = dir.path().join("data");
    let chain_dir = dir.path().join("chain");
    let http_port = common::random_port();
    let ws_port = common::random_port();
    let p2p_port = common::random_port();

    let created = wallet(&[
        "wallet",
        "new",
        "--data-dir",
        data_dir.to_str().unwrap(),
        "--language",
        "ru",
        "--words",
        "12",
    ]);
    let mnemonic = created
        .lines()
        .find_map(|line| line.strip_prefix("mnemonic: "))
        .expect("mnemonic line")
        .to_string();
    let sender = created
        .lines()
        .find_map(|line| line.strip_prefix("address: "))
        .expect("address line")
        .to_string();

    let derived = wallet(&[
        "wallet",
        "derive",
        PATH,
        "--data-dir",
        data_dir.to_str().unwrap(),
    ]);
    assert!(
        derived.contains(&format!("address: {sender}")),
        "derive must reproduce the imported address: {derived}"
    );
    let xpub = wallet(&[
        "wallet",
        "export-xpub",
        "--data-dir",
        data_dir.to_str().unwrap(),
    ]);
    assert!(xpub.trim().starts_with("xpub"));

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
    let config_text = toml::to_string_pretty(&config).expect("config serialization");
    assert!(!config_text.contains(&mnemonic));
    let config_path = dir.path().join("config.toml");
    std::fs::write(&config_path, config_text).expect("write config");

    {
        let chain = common::create_test_blockchain(&chain_dir);
        assert!(
            chain
                .grant_initial_balance_to_first_wallet(&sender)
                .expect("grant must apply"),
            "grant block must be created"
        );
        assert!(
            chain.get_balance(&sender) > 0,
            "grant balance must be visible"
        );
        chain.save_state();
    }
    {
        let reopened = common::create_test_blockchain(&chain_dir);
        assert!(
            reopened.get_balance(&sender) > 0,
            "grant balance must persist"
        );
    }

    let node = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(["--config", config_path.to_str().unwrap(), "--headless"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("node subprocess");
    let node = NodeGuard(node);
    wait_for_rpc(http_port);

    let signed = wallet(&[
        "--send",
        "--sign",
        "--data-dir",
        data_dir.to_str().unwrap(),
        "--from",
        &sender,
        "--to",
        &sender,
        "--value",
        "100",
        "--nonce",
        "1",
    ]);
    let raw = signed.trim().strip_prefix("0x").expect("0x raw tx");
    let request = post_rpc(
        http_port,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "eth_sendRawTransaction",
            "params": [format!("0x{raw}")]
        }),
    );
    let result = request
        .get("result")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("RPC rejected tx: {request}"));
    println!("CLI signed tx accepted by RPC: {result}");

    let replay = post_rpc(
        http_port,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "eth_sendRawTransaction",
            "params": [format!("0x{raw}")]
        }),
    );
    assert_eq!(replay["error"]["code"], -32042);

    let mnemonic_obj =
        Mnemonic::from_phrase(&mnemonic, Language::Russian).expect("mnemonic parses");
    let seed = mnemonic_obj.to_seed("");
    let secret = derive_secret_key(&seed, &DerivationPath::from_str(PATH).unwrap()).unwrap();
    let mut expected = Transaction::transfer(&sender, &sender, 100, 1, CHAIN_ID_REGTEST);
    common::sign_transaction(&mut expected, &secret);
    assert_eq!(result, format!("0x{}", hex::encode(txid(&expected))));
    assert_eq!(
        hex::decode(raw).unwrap(),
        serialize_transaction_signed(&expected)
    );

    drop(node);
}

struct NodeGuard(Child);

impl Drop for NodeGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
