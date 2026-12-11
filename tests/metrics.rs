#![cfg(feature = "metrics")]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

mod common;

struct NodeGuard(Child);

impl Drop for NodeGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_tcp(port: u16) {
    for _ in 0..300 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("metrics listener on {port} never became ready");
}

fn request(port: u16, method: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("metrics listener");
    let request = format!(
        "{method} /metrics HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("http header terminator");
    let head = String::from_utf8_lossy(&raw[..split]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .expect("http status");
    (
        status,
        String::from_utf8_lossy(&raw[split + 4..]).into_owned(),
    )
}

#[test]
fn metrics_endpoint_is_opt_in_read_only_and_exposes_the_declared_series() {
    let dir = common::TestDir::new("metrics_e2e");
    std::fs::create_dir_all(dir.path()).unwrap();
    let p2p_port = common::random_port();
    let mut metrics_port = common::random_port();
    while metrics_port == p2p_port {
        metrics_port = common::random_port();
    }

    let mut config = strangecoin::config::Config {
        data_dir: dir.path().join("data"),
        ..Default::default()
    };
    config.network.listen_addr = format!("127.0.0.1:{p2p_port}").parse().unwrap();
    config.network.seeds = vec![];
    config.storage.path = dir.path().join("chain");
    config.metrics.enabled = true;
    config.metrics.port = metrics_port;
    let config_path = dir.path().join("config.toml");
    std::fs::write(&config_path, toml::to_string_pretty(&config).unwrap()).unwrap();

    let node = Command::new(env!("CARGO_BIN_EXE_strangecoin"))
        .args(["--config", config_path.to_str().unwrap(), "--headless"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("node subprocess");
    let _node = NodeGuard(node);
    wait_tcp(metrics_port);

    let (status, body) = request(metrics_port, "GET");
    assert_eq!(status, 200);
    for name in [
        "strangecoin_peers_connected",
        "strangecoin_mempool_txs",
        "strangecoin_blocks_applied_total",
        "strangecoin_tip_height",
        "strangecoin_block_time_seconds",
        "strangecoin_gas_used_tip",
        "strangecoin_storage_cache_hits",
        "strangecoin_storage_cf_meta_size_bytes",
        "strangecoin_rpc_request_duration_seconds",
        "strangecoin_mcp_request_duration_seconds",
        "strangecoin_acp_duration_seconds",
        "strangecoin_indexer_available",
        "strangecoin_faucet_available",
        "strangecoin_tip_lag_blocks",
        "strangecoin_sync_status",
    ] {
        assert!(body.contains(name), "missing metric {name}");
    }

    let (write_status, _) = request(metrics_port, "POST");
    assert_eq!(write_status, 405);
}
