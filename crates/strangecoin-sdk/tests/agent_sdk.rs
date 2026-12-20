//! AI-P05 КГ — Rust agent SDK round-trip against the real MCP server wire.
//!
//! The client drives `serve_stdio` over `tokio::io::duplex` and verifies every
//! Ed25519 response envelope. No sockets, no sleeps, no RNG: the mock backend
//! is a pure function of its seeded state (invariant #23).

use std::collections::BTreeMap;
use std::sync::Arc;

use strangecoin_core::types::{Block, Transaction};
use strangecoin_core::vm::TxStatus;
use strangecoin_mcp::stdio::serve_stdio;
use strangecoin_mcp::{
    CallOutcome, ContractInfo, McpBackend, McpError, McpEvent, McpServer, PaymasterInfoView,
    PaymasterQuoteView, TxRecord, UserOpStatusView,
};
use strangecoin_net::NodeKeypair;
use strangecoin_sdk::{tool_output, McpClient};

fn mock_block(index: u64) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: 1_700_000_000 + index,
        transactions: Vec::new(),
        previous_hash: if index == 0 {
            "0".repeat(64)
        } else {
            format!("{:064x}", index - 1)
        },
        hash: format!("{index:064x}"),
        nonce: index,
        target: "ff".repeat(32),
        consensus_version: 1,
        state_root: [index as u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

struct MockBackend {
    blocks: Vec<Block>,
    balances: BTreeMap<String, u64>,
}

impl McpBackend for MockBackend {
    fn tip_header(&self) -> Option<strangecoin_core::types::BlockHeader> {
        self.blocks.last().map(Block::header)
    }
    fn block_by_height(&self, height: u64) -> Option<Block> {
        usize::try_from(height)
            .ok()
            .and_then(|index| self.blocks.get(index))
            .cloned()
    }
    fn block_by_hash(&self, hash_hex: &str) -> Option<Block> {
        self.blocks
            .iter()
            .find(|block| block.hash == hash_hex)
            .cloned()
    }
    fn get_balance(&self, address: &str) -> u64 {
        self.balances.get(address).copied().unwrap_or(0)
    }
    fn get_nonce(&self, _address: &str) -> u64 {
        0
    }
    fn pending_balance(&self, address: &str) -> u64 {
        self.get_balance(address)
    }
    fn submit_tx(&self, _tx: Transaction) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock backend".into()))
    }
    fn call_contract(
        &self,
        _address: &str,
        _calldata: Vec<u8>,
        _gas_limit: u64,
    ) -> Result<CallOutcome, McpError> {
        Ok(CallOutcome {
            gas_used: 0,
            return_data: Vec::new(),
            logs: Vec::new(),
            status: TxStatus::Success,
        })
    }
    fn get_tx_with_receipt(&self, txid_hex: &str) -> Result<TxRecord, McpError> {
        Err(McpError::NotFound(format!("mock: {txid_hex}")))
    }
    fn contract_info(&self, address: &str) -> Result<ContractInfo, McpError> {
        Err(McpError::NotFound(format!("mock: {address}")))
    }
    fn subscribe_events(&self) -> tokio::sync::mpsc::Receiver<McpEvent> {
        let (_tx, rx) = tokio::sync::mpsc::channel(1);
        rx
    }
    fn user_op_status(&self, hash_hex: &str) -> Result<UserOpStatusView, McpError> {
        Err(McpError::NotFound(format!("mock userop: {hash_hex}")))
    }
    fn paymaster_info(&self) -> Result<PaymasterInfoView, McpError> {
        Err(McpError::Unsupported("mock has no paymaster".into()))
    }
    fn paymaster_quote(
        &self,
        _: &str,
        _: &strangecoin_core::UserOperation,
    ) -> Result<PaymasterQuoteView, McpError> {
        Err(McpError::Unsupported("mock has no paymaster".into()))
    }
    fn submit_user_op(&self, _: strangecoin_core::UserOperation) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock".into()))
    }
}

fn test_address() -> String {
    let secret = secp256k1::SecretKey::from_slice(&[1u8; 32]).expect("fixed seed");
    let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &secret);
    strangecoin_core::address::encode_address(&public, 3).expect("regtest address")
}

fn seeded_backend() -> MockBackend {
    let mut balances = BTreeMap::new();
    balances.insert(test_address(), 42);
    MockBackend {
        blocks: (0..3).map(mock_block).collect(),
        balances,
    }
}

#[tokio::test]
async fn mcp_client_tools_and_resources_round_trip_with_signed_responses() {
    let signer = NodeKeypair::from_seed([7u8; 32]);
    let server = McpServer::new(Arc::new(seeded_backend()), signer.clone());
    let (client_io, server_io) = tokio::io::duplex(128 * 1024);
    let (server_read, server_write) = tokio::io::split(server_io);
    let task = tokio::spawn(async move {
        serve_stdio(server, server_read, server_write)
            .await
            .expect("serve stdio");
    });

    let mut client = McpClient::new(client_io);
    let tools = client.tools().await.expect("tools/list");
    assert_eq!(
        tools,
        strangecoin_sdk::mcp_catalog::MCP_TOOL_NAMES
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    );

    let balance = client
        .get_balance(&test_address())
        .await
        .expect("get_balance");
    assert_eq!(
        balance.get("confirmed").and_then(|v| v.as_str()),
        Some("42")
    );
    let tip = client
        .read_resource("chain://tip")
        .await
        .expect("chain://tip");
    assert!(
        tip.contains("\"height\":2"),
        "unexpected tip resource: {tip}"
    );
    client.shutdown().await.expect("shutdown");
    task.await.expect("server task");
}

#[test]
fn tool_output_unwraps_payload_and_rejects_tool_errors() {
    let call_result = serde_json::json!({
        "content": [{"type": "text", "text": "{\"confirmed\":\"42\"}"}],
        "isError": false,
    });
    assert_eq!(
        tool_output(&call_result).unwrap(),
        serde_json::json!({"confirmed": "42"})
    );
    let failed = serde_json::json!({
        "content": [{"type": "text", "text": "rejected by backend"}],
        "isError": true,
    });
    assert!(tool_output(&failed).is_err());
}
