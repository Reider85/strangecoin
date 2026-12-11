//! AI-P09 / BF-S4-P07: run the real cookbook (a) examples against a live
//! in-process node. The old CI step called a mock-transport stand-in; this
//! test drives the exact Python/TypeScript files a reader copies from the
//! cookbook, with only the RPC URL injected via `STRANGECOIN_AGENT_RPC_URL`.
//!
//! Python and Node are preinstalled on ubuntu-latest. Locally a missing
//! interpreter (or a missing TS build) skips that leg with a stated reason —
//! the SDK unit suites keep their own deterministic mock transports.

#![cfg(feature = "rpc")]

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use strangecoin::test_support::{create_test_blockchain, random_port, TestDir};
use strangecoin_api::{ChainBackend, JsonRpcServer, RpcServerConfig};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn available(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn run(
    program: &str,
    extra: &[&str],
    script: &Path,
    url: &str,
    pythonpath: Option<&Path>,
) -> String {
    let mut command = Command::new(program);
    for arg in extra {
        command.arg(arg);
    }
    command.arg(script).env("STRANGECOIN_AGENT_RPC_URL", url);
    if let Some(path) = pythonpath {
        command.env("PYTHONPATH", path);
    }
    let output = command
        .output()
        .unwrap_or_else(|err| panic!("{program}: {err}"));
    assert!(
        output.status.success(),
        "{program} cookbook example failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("chain: 3"), "regtest chain id: {stdout}");
    assert!(stdout.contains("tip:"), "live tip read: {stdout}");
    stdout
}

#[tokio::test]
async fn cookbook_single_agent_read_examples_use_the_live_node() {
    let dir = TestDir::new("cookbook_live_smoke");
    let facade = create_test_blockchain(dir.path());
    let http_addr: SocketAddr = format!("127.0.0.1:{}", random_port()).parse().unwrap();
    let ws_addr: SocketAddr = format!("127.0.0.1:{}", random_port()).parse().unwrap();
    let backend: Arc<dyn ChainBackend> = Arc::new(facade);
    let server = JsonRpcServer::new(
        RpcServerConfig {
            http_addr,
            ws_addr,
            ..Default::default()
        },
        backend,
    );
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move {
        let _ = server.serve(stop).await;
    });
    for _ in 0..200 {
        if TcpStream::connect(http_addr).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        TcpStream::connect(http_addr).is_ok(),
        "in-process RPC listener did not start"
    );

    let root = repo_root();
    let url = format!("http://{http_addr}/rpc");

    if let Some(python) = ["python3", "python"].into_iter().find(|p| available(p)) {
        let script = root.join("examples/agent_cookbook/python/single_agent_on_chain_read.py");
        let pythonpath = root.join("sdk/python");
        let url_leg = url.clone();
        tokio::task::spawn_blocking(move || {
            run(python, &[], &script, &url_leg, Some(&pythonpath));
        })
        .await
        .expect("Python cookbook leg");
    } else {
        eprintln!("skip Python cookbook example: python3/python unavailable locally");
    }

    let ts_build = root.join("sdk/typescript/dist/index.js");
    if available("node") && ts_build.is_file() {
        let script = root.join("examples/agent_cookbook/typescript/single_agent_on_chain_read.ts");
        let url_leg = url.clone();
        tokio::task::spawn_blocking(move || {
            run(
                "node",
                &["--experimental-strip-types"],
                &script,
                &url_leg,
                None,
            );
        })
        .await
        .expect("TypeScript cookbook leg");
    } else {
        eprintln!("skip TypeScript cookbook example: node or sdk/typescript/dist missing");
    }

    shutdown.store(true, Ordering::Relaxed);
    let _ = task.await;
}
