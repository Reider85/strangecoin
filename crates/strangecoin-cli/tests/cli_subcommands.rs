use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use strangecoin_api::backend::{ChainBackend, MockChainBackend};
use strangecoin_api::{JsonRpcServer, RpcServerConfig};

fn binary() -> String {
    env!("CARGO_BIN_EXE_cargo-strangecoin").to_string()
}

fn run(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(binary())
        .args(args)
        .output()
        .expect("cargo-strangecoin binary");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn new_then_test_runs_without_a_node() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Demo");
    let (code, _, stderr) = run(&["strangecoin", "new", "Demo", dir.path().to_str().unwrap()]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(project.join("contract.wat").exists());
    assert!(project.join("src/lib.rs").exists());
    assert!(std::fs::read_to_string(project.join("Cargo.toml"))
        .unwrap()
        .contains("name = \"Demo\""));

    let project_arg = project.to_str().unwrap();
    let (code, stdout, stderr) = run(&["strangecoin", "test", project_arg]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("height: 1 -> 2"), "stdout: {stdout}");
    assert!(stdout.contains("return: 2a000000"), "stdout: {stdout}");

    let (code, second, _) = run(&["strangecoin", "test", project_arg]);
    assert_eq!(code, 0);
    assert_eq!(stdout, second, "test output must be deterministic");
}

#[test]
fn fuzz_soak_is_deterministic() {
    let (code, stdout, stderr) = run(&["strangecoin", "fuzz", "counter_get", "--soak"]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("cases: 4"), "stdout: {stdout}");
    let (_, second, _) = run(&["strangecoin", "fuzz", "counter_get", "--soak"]);
    assert_eq!(stdout, second);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_rejects_substituted_code_with_exit_two() {
    let http_port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut ws_port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    while ws_port == http_port {
        ws_port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
    }
    let config = RpcServerConfig {
        http_addr: SocketAddr::from(([127, 0, 0, 1], http_port)),
        ws_addr: SocketAddr::from(([127, 0, 0, 1], ws_port)),
        ..Default::default()
    };
    let server = JsonRpcServer::new(
        config,
        Arc::new(MockChainBackend::default()) as Arc<dyn ChainBackend>,
    );
    let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move {
        let _ = server.serve(stop).await;
    });
    let address = format!("127.0.0.1:{http_port}");
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(&address).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let dir = tempfile::tempdir().unwrap();
    let code_path: PathBuf = dir.path().join("fake.wat");
    std::fs::write(&code_path, b"(module)").unwrap();
    let (code, stdout, _) = run(&[
        "strangecoin",
        "verify",
        "rsc1missing",
        "--code",
        code_path.to_str().unwrap(),
        "--rpc",
        &address,
    ]);
    shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
    task.abort();
    assert_eq!(code, 2, "stdout: {stdout}");
    assert!(stdout.contains("result: mismatch"), "stdout: {stdout}");
}
