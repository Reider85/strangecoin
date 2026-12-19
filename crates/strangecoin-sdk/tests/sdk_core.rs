use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use strangecoin_api::backend::{ChainBackend, ChainEvent, MockChainBackend};
use strangecoin_api::{JsonRpcServer, RpcServerConfig};
use strangecoin_core::abi::{AbiDocument, AbiType};
use strangecoin_core::Transaction;
use strangecoin_sdk::abi::{generate_rust_client, write_json_abi};
use strangecoin_sdk::{ContractFactory, Devnet, InMemorySigner, RpcClient, SdkError};
use strangecoin_wallet::Signer;

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("free port");
    listener.local_addr().expect("local addr").port()
}

async fn spawn_server(
    backend: Arc<MockChainBackend>,
) -> (RpcClient, Arc<AtomicBool>, tokio::task::JoinHandle<()>) {
    let http_port = free_port();
    let mut ws_port = free_port();
    while ws_port == http_port {
        ws_port = free_port();
    }
    let config = RpcServerConfig {
        http_addr: SocketAddr::from(([127, 0, 0, 1], http_port)),
        ws_addr: SocketAddr::from(([127, 0, 0, 1], ws_port)),
        ..Default::default()
    };
    let http_addr = config.http_addr;
    let ws_addr = config.ws_addr;
    let server = JsonRpcServer::new(config, backend as Arc<dyn ChainBackend>);
    let shutdown = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&shutdown);
    let task = tokio::spawn(async move {
        let _ = server.serve(stop).await;
    });
    let address = format!("127.0.0.1:{http_port}");
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(&address).await.is_ok() {
            return (RpcClient::new(http_addr, ws_addr), shutdown, task);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("RPC listener never became ready");
}

#[tokio::test]
async fn rpc_client_covers_every_read_method() {
    let (client, shutdown, task) = spawn_server(Arc::new(MockChainBackend::default())).await;
    assert_eq!(client.chain_id().await.unwrap(), 1337);
    assert_eq!(client.block_number().await.unwrap(), 0);
    assert_eq!(client.gas_price().await.unwrap(), 0);
    assert_eq!(client.get_balance("rsc1test", "latest").await.unwrap(), 0);
    assert_eq!(
        client
            .get_transaction_count("rsc1test", "latest")
            .await
            .unwrap(),
        0
    );
    assert!(client
        .get_block_by_number("latest", false)
        .await
        .unwrap()
        .is_none());
    assert!(client
        .get_block_by_hash("0x00", false)
        .await
        .unwrap()
        .is_none());
    let zero_hash = format!("0x{}", "00".repeat(32));
    assert!(client
        .get_transaction_by_hash(&zero_hash)
        .await
        .unwrap()
        .is_none());
    assert!(client
        .get_transaction_receipt(&zero_hash)
        .await
        .unwrap()
        .is_none());
    assert!(client.get_logs(json!({})).await.unwrap().is_empty());
    let call_error = client
        .call_contract(json!({ "to": "rsc1test" }), "latest")
        .await
        .unwrap_err();
    assert!(matches!(call_error, SdkError::Rpc { code: -32043, .. }));
    assert!(client.get_code("rsc1test").await.unwrap().is_empty());
    assert!(client
        .get_storage_at("rsc1test", &[0u8; 32])
        .await
        .unwrap()
        .is_none());
    assert!(client.sc_get_tip().await.unwrap().is_none());
    let validators = client.sc_get_validator_set().await.unwrap();
    assert_eq!(validators["pos_active"], false);
    assert!(client.sc_get_mempool().await.unwrap().is_empty());
    let error = client.sc_get_witness(json!("latest")).await.unwrap_err();
    assert!(matches!(error, SdkError::Rpc { code, .. } if code == -32043));
    shutdown.store(true, Ordering::SeqCst);
    task.abort();
}

#[tokio::test]
async fn rpc_client_ws_subscription_receives_new_heads() {
    let backend = Arc::new(MockChainBackend::default());
    let (client, shutdown, task) = spawn_server(Arc::clone(&backend)).await;
    let mut subscription = client.subscribe("newHeads").await.unwrap();
    assert_eq!(subscription.id(), "0x1");
    backend.emit(ChainEvent::NewHead {
        height: 12,
        hash: "ab".repeat(32),
    });
    let notification = subscription.next().await.unwrap();
    assert_eq!(notification["number"], "0xc");
    assert_eq!(notification["hash"], format!("0x{}", "ab".repeat(32)));
    assert!(subscription.close().await.unwrap());
    shutdown.store(true, Ordering::SeqCst);
    task.abort();
}

#[tokio::test]
async fn contract_verify_accepts_match_and_rejects_substituted_code() {
    let wat = include_str!("../../../templates/contract/contract.wat");
    let address = "rsc1contract";
    let mut backend = MockChainBackend::default();
    backend
        .codes
        .insert(address.to_string(), wat.as_bytes().to_vec());
    let (client, shutdown, task) = spawn_server(Arc::new(backend)).await;
    let factory = ContractFactory::new(&client, 1337);
    let good = factory.verify(address, wat.as_bytes()).await.unwrap();
    assert!(good.matched);
    let bad = factory
        .verify(address, b"substitute".as_slice())
        .await
        .unwrap();
    assert!(!bad.matched);
    assert_ne!(good.local_hash, bad.local_hash);
    shutdown.store(true, Ordering::SeqCst);
    task.abort();
}

#[test]
fn abi_macro_and_codegen_are_deterministic() {
    let document: AbiDocument = strangecoin_sdk::contract_abi! {
        name = "Counter";
        fn increment(by: AbiType::Uint(64)) -> (AbiType::Uint(64)) [nonpayable];
        fn get() -> (AbiType::Uint(64)) [view];
    };
    let first = generate_rust_client(&document);
    let second = generate_rust_client(&document);
    assert_eq!(first, second);
    assert!(first.contains("pub fn increment"));
    assert!(first.contains("pub fn get"));
    assert!(first.find("pub fn get").unwrap() < first.find("pub fn increment").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("counter.abi.json");
    write_json_abi(&document, &path).unwrap();
    let parsed: AbiDocument =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(parsed, document);
}

#[test]
fn in_memory_signer_produces_verifiable_signature() {
    let signer = InMemorySigner::from_bytes([0x11; 32], 3).unwrap();
    let mut tx = Transaction::transfer(signer.address(), "rsc1recipient", 10, 1, 3);
    signer
        .sign_transaction(&mut tx, "m/44'/1234'/0'/0/0")
        .unwrap();
    strangecoin_core::consensus::verify_transaction(&tx).unwrap();
}

#[test]
fn devnet_runs_wat_in_process_deterministically() {
    let wat = include_str!("../../../templates/contract/contract.wat");
    let mut first = Devnet::new().unwrap();
    let mut second = Devnet::new().unwrap();
    let first_run = first.run(wat, Vec::new()).unwrap();
    let second_run = second.run(wat, Vec::new()).unwrap();
    assert_eq!(first_run, second_run);
    assert!(first_run.success);
    assert_eq!(first.tip_height(), 2);
    assert_eq!(first_run.return_data, vec![42, 0, 0, 0]);
    let before = first.tip_height();
    first.advance(3);
    assert_eq!(first.tip_height(), before + 3);
}

#[test]
fn devnet_prefunds_ten_deterministic_accounts() {
    let devnet = Devnet::new().unwrap();
    // genesis (0) + one synthetic pre-fund block (1)
    assert_eq!(devnet.tip_height(), 1);
    let addresses = strangecoin_sdk::devnet_core::dev_account_addresses().unwrap();
    assert_eq!(addresses.len(), 10);
    for address in &addresses {
        assert_eq!(
            devnet.facade().get_balance(address),
            strangecoin_sdk::devnet_core::DEVNET_PREFUND_AMOUNT
        );
    }
    assert_eq!(devnet.facade().total_supply(), 10_000);
}

#[test]
fn devnet_mine_100_is_byte_identical_and_height_based() {
    let mut first = Devnet::new().unwrap();
    let mut second = Devnet::new().unwrap();
    let first_blocks = first.mine(100).unwrap();
    let second_blocks = second.mine(100).unwrap();
    assert_eq!(first_blocks.len(), 100);
    assert_eq!(
        first_blocks
            .iter()
            .map(|b| b.hash.clone())
            .collect::<Vec<_>>(),
        second_blocks
            .iter()
            .map(|b| b.hash.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(first.tip_height(), 101);
    for (offset, block) in first_blocks.iter().enumerate() {
        let height = offset as u64 + 2;
        assert_eq!(block.index, height);
        assert_eq!(block.timestamp, height);
    }
}

#[test]
fn devnet_fork_from_snapshot_restores_state_root() {
    let mut devnet = Devnet::new().unwrap();
    let blocks = devnet.mine(3).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("devnet.scsnap");
    strangecoin::storage::export_snapshot(
        devnet.facade().storage_engine().as_ref(),
        &path,
        strangecoin_sdk::devnet_core::DEVNET_CHAIN_ID,
    )
    .unwrap();

    let forked = Devnet::fork_from_snapshot(&path).unwrap();
    assert_eq!(forked.tip_height(), blocks.last().unwrap().index);
    assert_eq!(
        forked.facade().tip().unwrap().state_root,
        devnet.facade().tip().unwrap().state_root
    );
    for address in strangecoin_sdk::devnet_core::dev_account_addresses().unwrap() {
        assert_eq!(forked.facade().get_balance(&address), 1000);
    }
}
