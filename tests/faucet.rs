//! S4-core-P06: local-devnet end-to-end evidence for the faucet backend.
//! Uses the real `strangecoin` and `faucet` binaries and the devnet-only
//! mnemonic — no mainnet keys, no external captcha provider.

#![cfg(feature = "faucet")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use serde_json::{json, Value};
use strangecoin::devnet_core::DEVNET_ONLY_MNEMONIC;
use strangecoin::faucet::{FaucetConfig, HotWallet};

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_tcp(port: u16, label: &str) {
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("{label} did not listen on 127.0.0.1:{port}");
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    http_with_headers(port, method, path, body, &[])
}

fn http_with_headers(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("listener");
    let body = body.unwrap_or("");
    let extra = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect::<String>();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("http header terminator");
    let head = String::from_utf8_lossy(&raw[..split]);
    let status: u16 = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .expect("http status");
    let result = serde_json::from_slice(&raw[split + 4..]).unwrap_or(Value::Null);
    (status, result)
}

fn distinct_ports() -> (u16, u16) {
    let first = strangecoin::test_support::random_port();
    let mut second = strangecoin::test_support::random_port();
    while second == first {
        second = strangecoin::test_support::random_port();
    }
    (first, second)
}

struct Fixture {
    _dir: strangecoin::test_support::TestDir,
    _node: ChildGuard,
    _faucet: ChildGuard,
    rpc_port: u16,
    faucet_port: u16,
    config_path: PathBuf,
    agents_dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        Self::new_with(tag, false)
    }

    fn new_with(tag: &str, trusted_proxy: bool) -> Self {
        let dir = strangecoin::test_support::TestDir::new(tag);
        let chain_dir = dir.path().join("chain");
        let state_dir = dir.path().join("state");
        let agents_dir = dir.path().join("agents");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(&agents_dir).unwrap();

        let (rpc_port, ws_port) = distinct_ports();
        let node = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
            .args([
                "devnet",
                "start",
                "--data-dir",
                chain_dir.to_str().unwrap(),
                "--rpc-port",
                &rpc_port.to_string(),
                "--ws-port",
                &ws_port.to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_tcp(rpc_port, "devnet rpc");

        let config = FaucetConfig {
            state_path: state_dir,
            amount_per_request: 1,
            min_balance: 1,
            chain_id: 3,
            trusted_proxy_headers: trusted_proxy,
            trusted_proxy_cidrs: if trusted_proxy {
                vec!["127.0.0.1/32".into()]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let (_, keystore) = HotWallet::init(&config, "testpass", DEVNET_ONLY_MNEMONIC).unwrap();
        let faucet_port = strangecoin::test_support::random_port();
        let config = FaucetConfig {
            keystore_path: keystore,
            listen_addr: format!("127.0.0.1:{faucet_port}"),
            rpc_http: format!("127.0.0.1:{rpc_port}"),
            ..config
        };
        let config_path = dir.path().join("faucet.toml");
        std::fs::write(&config_path, toml::to_string_pretty(&config).unwrap()).unwrap();

        let faucet = Command::new(env!("CARGO_BIN_EXE_faucet"))
            .args(["serve", "--config", config_path.to_str().unwrap()])
            .env("STRANGECOIN_FAUCET_PASSWORD", "testpass")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_tcp(faucet_port, "faucet api");
        Self {
            _dir: dir,
            _node: ChildGuard(node),
            _faucet: ChildGuard(faucet),
            rpc_port,
            faucet_port,
            config_path,
            agents_dir,
        }
    }
}

#[test]
fn faucet_funds_devnet_and_enforces_daily_limit() {
    let fixture = Fixture::new("faucet_e2e_http");
    let recipient = strangecoin::devnet_core::dev_account_address(1).unwrap();
    let payload = json!({ "address": recipient, "captcha_token": "" }).to_string();

    let (status, first) = http(fixture.faucet_port, "POST", "/fund", Some(&payload));
    assert_eq!(status, 200, "first fund response: {first}");
    let txid = first["txid"].as_str().expect("fund returns txid");
    assert!(txid.starts_with("0x"));

    let (status, second) = http(fixture.faucet_port, "POST", "/fund", Some(&payload));
    assert_eq!(status, 429, "second fund response: {second}");
    assert_eq!(second["error"], "rate_limited");

    let (status, status_body) = http(fixture.faucet_port, "GET", "/status", None);
    assert_eq!(status, 200);
    assert_eq!(status_body["chain_id"], 3);
    assert!(!status_body["captcha_required"].as_bool().unwrap());
    // devnet `mine` crafts empty blocks, so the prefunded balance stays 1000
    // until a block includes the tx — verify mempool admission instead.
    assert_eq!(status_body["balance"], 1000);

    let rpc_payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "eth_getTransactionByHash",
        "params": [txid],
    })
    .to_string();
    let (_, rpc_response) = http(fixture.rpc_port, "POST", "/rpc", Some(&rpc_payload));
    assert!(
        rpc_response["result"].is_object(),
        "funded tx missing from node mempool: {rpc_response}"
    );
}

#[test]
fn faucet_enforces_daily_limit_per_forwarded_client_ip() {
    let fixture = Fixture::new_with("faucet_e2e_xff", true);
    let first = json!({
        "address": strangecoin::devnet_core::dev_account_address(1).unwrap(),
        "captcha_token": "",
    })
    .to_string();
    let second = json!({
        "address": strangecoin::devnet_core::dev_account_address(2).unwrap(),
        "captcha_token": "",
    })
    .to_string();

    let (status, body) = http_with_headers(
        fixture.faucet_port,
        "POST",
        "/fund",
        Some(&first),
        &[("X-Forwarded-For", "203.0.113.1")],
    );
    assert_eq!(status, 200, "first client: {body}");
    let (status, body) = http_with_headers(
        fixture.faucet_port,
        "POST",
        "/fund",
        Some(&first),
        &[("X-Forwarded-For", "203.0.113.1")],
    );
    assert_eq!(
        status, 429,
        "first client is limited after one request: {body}"
    );
    assert_eq!(body["error"], "rate_limited");
    let (status, body) = http_with_headers(
        fixture.faucet_port,
        "POST",
        "/fund",
        Some(&second),
        &[("X-Forwarded-For", "203.0.113.2")],
    );
    // A distinct bucket must not be `rate_limited`. The submit can still be
    // rejected by the devnet's RBF guard (both funds share the hot-wallet
    // nonce); only the quota verdict is under test here.
    assert_ne!(status, 429, "second client has its own bucket: {body}");
    assert_ne!(body["error"], "rate_limited", "second client: {body}");
}

#[test]
fn faucet_fund_agent_emits_jsonl_for_ai_p05() {
    let fixture = Fixture::new("faucet_e2e_agent");
    let output = Command::new(env!("CARGO_BIN_EXE_faucet"))
        .args([
            "fund-agent",
            "--config",
            fixture.config_path.to_str().unwrap(),
            "--count",
            "3",
            "--amount",
            "1",
            "--agents-dir",
            fixture.agents_dir.to_str().unwrap(),
        ])
        .env("STRANGECOIN_FAUCET_PASSWORD", "testpass")
        .env("STRANGECOIN_FAUCET_AGENT_MNEMONIC", DEVNET_ONLY_MNEMONIC)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fund-agent failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 3);
    for (index, line) in lines.iter().enumerate() {
        let record: Value = serde_json::from_str(line).unwrap();
        assert_eq!(record["index"].as_u64().unwrap(), index as u64);
        assert_eq!(
            record["agent_id"].as_str().unwrap(),
            format!("agent-{index}")
        );
        assert!(record["address"].as_str().unwrap().starts_with("rsc1"));
        assert!(record["txid"].as_str().unwrap().starts_with("0x"));
        assert!(std::path::Path::new(record["keystore"].as_str().unwrap()).exists());
    }
}
