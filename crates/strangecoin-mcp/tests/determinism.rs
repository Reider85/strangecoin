//! AI-P02 — extra determinism suite behind `--features determinism-fuzz`
//! (КГ: `cargo test --features determinism-fuzz`). The always-on real-facade
//! 3-node cross-check lives in the root `tests/mcp_server.rs`; this file
//! exercises the pure protocol layer over identical mock state, where the
//! serialization/signing pipeline can be byte-compared with zero chain
//! dependencies.

#![cfg(feature = "determinism-fuzz")]

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;
use strangecoin_core::economics::fee_market::TRANSFER_GAS_COST;
use strangecoin_core::types::{Block, BlockHeader, CallTx, Transaction, TransferTx};
use strangecoin_core::vm::BLOCK_GAS_LIMIT;
use strangecoin_mcp::{
    CallOutcome, ContractInfo, McpBackend, McpError, McpEvent, McpServer, PaymasterInfoView,
    PaymasterQuoteView, RequestCtx, TransportKind, TxRecord, UserOpStatusView,
};
use strangecoin_net::NodeKeypair;

fn mock_block(index: u64) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: 1_700_000_000 + index,
        transactions: (0..3u64)
            .map(|i| {
                Transaction::Transfer(TransferTx {
                    from: format!("sc1-from-{index}-{i}"),
                    to: format!("sc1-to-{index}-{i}"),
                    amount: 100 + i,
                    max_fee_per_gas: 1,
                    max_priority_fee_per_gas: 0,
                    nonce: i,
                    chain_id: 3,
                    signature: vec![index as u8, i as u8],
                    is_coinbase: false,
                })
            })
            .collect(),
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
    /// BF-S5-003: heights that `block_by_height` reports as absent.
    missing_height: Option<u64>,
}

/// One block reserving exactly `BLOCK_GAS_LIMIT` gas (BF-S5-002 golden vector).
fn full_mock_block(index: u64) -> Block {
    let mut block = mock_block(index);
    let mut transactions: Vec<Transaction> = (0..47)
        .map(|i| Transaction::transfer(&format!("sc1-from-{index}-{i}"), "sc1-to", 1, i, 3))
        .collect();
    transactions.push(Transaction::Call(CallTx {
        from: format!("sc1-from-{index}-47"),
        to: "sc1-to".to_string(),
        data: Vec::new(),
        value: 0,
        gas_limit: BLOCK_GAS_LIMIT - 47 * TRANSFER_GAS_COST, // 13_000
        max_fee_per_gas: 1,
        max_priority_fee_per_gas: 0,
        nonce: 47,
        chain_id: 3,
        signature: Vec::new(),
    }));
    block.transactions = transactions;
    block
}

impl MockBackend {
    fn seeded() -> Self {
        let mut balances = BTreeMap::new();
        balances.insert("rsc1-address-placeholder".to_string(), 42);
        Self {
            blocks: (0..3).map(mock_block).collect(),
            balances,
            missing_height: None,
        }
    }

    fn full_block() -> Self {
        Self {
            blocks: vec![full_mock_block(0)],
            balances: BTreeMap::new(),
            missing_height: None,
        }
    }

    /// Four blocks (tip height 3) with height 1 absent (BF-S5-003).
    fn gapped() -> Self {
        Self {
            blocks: (0..4)
                .map(|index| Block {
                    base_fee_per_gas: 512 + index,
                    ..mock_block(index)
                })
                .collect(),
            balances: BTreeMap::new(),
            missing_height: Some(1),
        }
    }
}

impl McpBackend for MockBackend {
    fn tip_header(&self) -> Option<BlockHeader> {
        self.blocks.last().map(|b| b.header())
    }
    fn block_by_height(&self, height: u64) -> Option<Block> {
        if self.missing_height == Some(height) {
            return None;
        }
        usize::try_from(height)
            .ok()
            .and_then(|i| self.blocks.get(i))
            .cloned()
    }
    fn block_by_hash(&self, hash_hex: &str) -> Option<Block> {
        self.blocks.iter().find(|b| b.hash == hash_hex).cloned()
    }
    fn get_balance(&self, address: &str) -> u64 {
        self.balances.get(address).copied().unwrap_or(0)
    }
    fn get_nonce(&self, _: &str) -> u64 {
        0
    }
    fn pending_balance(&self, address: &str) -> u64 {
        self.get_balance(address)
    }
    fn submit_tx(&self, _: Transaction) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock".into()))
    }
    fn call_contract(&self, _: &str, _: Vec<u8>, _: u64) -> Result<CallOutcome, McpError> {
        Err(McpError::NotFound("mock".into()))
    }
    fn get_tx_with_receipt(&self, txid: &str) -> Result<TxRecord, McpError> {
        Err(McpError::NotFound(format!("mock: {txid}")))
    }
    fn contract_info(&self, addr: &str) -> Result<ContractInfo, McpError> {
        Err(McpError::NotFound(format!("mock: {addr}")))
    }
    fn subscribe_events(&self) -> tokio::sync::mpsc::Receiver<McpEvent> {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        // S5-mcp-P02: deterministic event sequence so the new event types are
        // exercised by the SSE push path (not only by filter validation).
        for event in [
            McpEvent::BlockApplied {
                height: 2,
                hash: "2222".to_string(),
            },
            McpEvent::FeeDelta {
                height: 2,
                base_fee_before: 10,
                base_fee_after: 11,
                suggested_tip: 2,
                fee_market_active: true,
            },
            McpEvent::UserOpLifecycle {
                height: 2,
                hash: "ab".repeat(32),
                state: "submitted".into(),
                sender: Some("rsc1-address-placeholder".into()),
                nonce: Some(0),
                reason: None,
            },
            McpEvent::EscrowFeeContext {
                height: 2,
                task_hash: "cd".repeat(32),
                state: "Settled".into(),
                base_fee: 11,
                suggested_tip: 2,
                fee_market_active: true,
            },
        ] {
            let _ = tx.try_send(event);
        }
        drop(tx);
        rx
    }
    fn user_op_status(&self, hash_hex: &str) -> Result<UserOpStatusView, McpError> {
        Err(McpError::NotFound(format!("mock userop: {hash_hex}")))
    }
    fn paymaster_info(&self) -> Result<PaymasterInfoView, McpError> {
        Ok(PaymasterInfoView {
            contract: "sc1paymaster".into(),
            enabled: false,
            floor: 1000,
            window_blocks: 2016,
            per_agent_quota: 10,
            max_gas_per_op: 500_000,
            whitelist: Vec::new(),
            allowed_methods: Vec::new(),
            rate_limit_per_minute: 60,
        })
    }
    fn paymaster_quote(
        &self,
        agent: &str,
        _: &strangecoin_core::UserOperation,
    ) -> Result<PaymasterQuoteView, McpError> {
        Ok(PaymasterQuoteView {
            contract: "sc1paymaster".into(),
            agent: agent.to_string(),
            deposit: 0,
            floor: 1000,
            quota_used: 0,
            quota_limit: 10,
            window: 0,
            max_gas_per_op: 500_000,
            verdict: "unavailable".into(),
        })
    }
    fn submit_user_op(&self, _: strangecoin_core::UserOperation) -> Result<[u8; 32], McpError> {
        Err(McpError::Rejected("mock".into()))
    }
}

/// Deterministic sample UserOp bytes for the economy-tool arms.
fn sample_userop_hex() -> String {
    let op = strangecoin_core::UserOperation {
        sender: "rsc1-address-placeholder".into(),
        nonce: 0,
        init_code: Vec::new(),
        call_data: vec![0xaa, 0xbb, 0xcc, 0xdd],
        gas_limits: strangecoin_core::UserGasLimits {
            validation: 10_000,
            execution: 100_000,
        },
        max_fee_per_gas: 10,
        max_priority_fee_per_gas: 1,
        paymaster_and_data: Vec::new(),
        signature: vec![0x11; 64],
    };
    hex::encode(strangecoin_core::encode_user_op(&op).expect("sample op encodes"))
}

fn three_servers() -> Vec<Arc<McpServer>> {
    let identity = NodeKeypair::from_seed([11u8; 32]);
    (0..3)
        .map(|_| {
            let backend: Arc<dyn McpBackend> = Arc::new(MockBackend::seeded());
            McpServer::new(backend, identity.clone())
        })
        .collect()
}

/// Every dispatch arm produces byte-identical signed envelopes across N=3.
#[test]
fn all_dispatch_arms_are_byte_identical_across_three_nodes() {
    let sample_hash = "ab".repeat(32);
    let sample_uri = format!("chain://userop/{sample_hash}");
    let requests = vec![
        json!({"jsonrpc":"2.0","id":1,"method":"initialize",
               "params":{"protocolVersion":"2024-11-05"}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"resources/list"}),
        json!({"jsonrpc":"2.0","id":4,"method":"resources/templates/list"}),
        json!({"jsonrpc":"2.0","id":5,"method":"resources/read",
               "params":{"uri":"chain://tip"}}),
        json!({"jsonrpc":"2.0","id":6,"method":"resources/read",
               "params":{"uri":"chain://block/2"}}),
        json!({"jsonrpc":"2.0","id":7,"method":"resources/read",
               "params":{"uri":"chain://block/deadbeef"}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call",
               "params":{"name":"get_block","arguments":{"height":1}}}),
        json!({"jsonrpc":"2.0","id":9,"method":"tools/call",
               "params":{"name":"get_balance","arguments":{"address":"rsc1-address-placeholder"}}}),
        json!({"jsonrpc":"2.0","id":10,"method":"tools/call",
               "params":{"name":"get_nonce","arguments":{"address":"garbage"}}}),
        json!({"jsonrpc":"2.0","id":11,"method":"tools/call",
               "params":{"name":"estimate_fee","arguments":{"tx":{"type":"transfer"}}}}),
        json!({"jsonrpc":"2.0","id":12,"method":"tools/call",
               "params":{"name":"subscribe_events","arguments":{}}}),
        json!({"jsonrpc":"2.0","id":17,"method":"resources/read",
               "params":{"uri":"chain://block/2","cursor":0,"limit":2}}),
        json!({"jsonrpc":"2.0","id":18,"method":"resources/read",
               "params":{"uri":"chain://block/2","cursor":2,"limit":2}}),
        json!({"jsonrpc":"2.0","id":19,"method":"resources/read",
               "params":{"uri":"chain://tip","cursor":0,"limit":2}}),
        json!({"jsonrpc":"2.0","id":20,"method":"resources/read",
               "params":{"uri":"chain://block/2","limit":99999}}),
        json!({"jsonrpc":"2.0","id":21,"method":"tools/call",
               "params":{"name":"subscribe_events","arguments":{"from_height":1,"limit":2}}}),
        json!({"jsonrpc":"2.0","id":22,"method":"tools/call",
                "params":{"name":"subscribe_events","arguments":{"cursor":3,"limit":2}}}),
        // S5-mcp-P01 economy arms (new tools/resources, byte-identical N=3).
        json!({"jsonrpc":"2.0","id":23,"method":"tools/call",
                "params":{"name":"fee_history","arguments":{"blocks":2,"limit":1}}}),
        json!({"jsonrpc":"2.0","id":24,"method":"tools/call",
                "params":{"name":"fee_history","arguments":{"blocks":2,"cursor":"1","limit":2}}}),
        json!({"jsonrpc":"2.0","id":25,"method":"tools/call",
                "params":{"name":"estimate_fee","arguments":{"to":"rsc1-address-placeholder","data":"0xaabbccdd","gas_limit":21000}}}),
        json!({"jsonrpc":"2.0","id":26,"method":"tools/call",
                "params":{"name":"get_userop_status","arguments":{"hash":sample_hash}}}),
        json!({"jsonrpc":"2.0","id":27,"method":"tools/call",
                "params":{"name":"paymaster_quote","arguments":{"agent":"agent-1","op":sample_userop_hex()}}}),
        json!({"jsonrpc":"2.0","id":28,"method":"tools/call",
                "params":{"name":"submit_userop","arguments":{"user_op":sample_userop_hex()}}}),
        json!({"jsonrpc":"2.0","id":29,"method":"resources/read",
                "params":{"uri":"chain://fees"}}),
        json!({"jsonrpc":"2.0","id":30,"method":"resources/read",
                "params":{"uri":sample_uri}}),
        json!({"jsonrpc":"2.0","id":31,"method":"resources/read",
                "params":{"uri":"chain://paymaster/sc1paymaster"}}),
        // S5-mcp-P02 (amendment 16): version negotiation + subscription arms.
        json!({"jsonrpc":"2.0","id":32,"method":"initialize",
                "params":{"protocolVersion":"2025-03-26"}}),
        json!({"jsonrpc":"2.0","id":33,"method":"tools/call",
                "params":{"name":"subscribe_events","arguments":{
                    "filter":{"event_types":["FeeDelta"]},"from_height":2,"limit":2}}}),
        json!({"jsonrpc":"2.0","id":34,"method":"tools/call",
                "params":{"name":"subscribe_events","arguments":{
                    "filter":{"event_types":["UserOpLifecycle"]},"cursor":1,"limit":2}}}),
        json!({"jsonrpc":"2.0","id":35,"method":"tools/call",
                "params":{"name":"subscribe_events","arguments":{
                    "filter":{"event_types":["EscrowFeeContext"]},"limit":4}}}),
        json!({"jsonrpc":"2.0","id":13,"method":"tools/call",
               "params":{"name":"no_such_tool","arguments":{}}}),
        json!({"jsonrpc":"2.0","id":14,"method":"shutdown"}),
        json!({"jsonrpc":"2.0","id":15,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":16,"method":"totally/unknown"}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    ];

    for request in requests {
        let mut encoded: Vec<Vec<u8>> = Vec::new();
        for server in three_servers() {
            let ctx = RequestCtx::new(TransportKind::Stdio);
            if let Some(response) = server.handle(request.clone(), &ctx) {
                strangecoin_mcp::signing::verify_envelope(&response)
                    .expect("signed envelope verifies");
                encoded.push(serde_json::to_vec(&response).expect("encodes"));
            }
        }
        // Notifications produce no response on every node alike; anything
        // that DID respond must match byte-for-byte (signed errors included).
        if !encoded.is_empty() {
            assert_eq!(encoded[0], encoded[1], "byte-identical: {request}");
            assert_eq!(encoded[1], encoded[2], "byte-identical: {request}");
        }
    }
}

/// Key identity is pinned: the same seed must sign the same bytes every
/// run (RFC 8032 determinism underpins the whole #23 cross-check).
#[test]
fn signatures_are_stable_across_server_instances() {
    let servers = three_servers();
    let ctx = RequestCtx::new(TransportKind::Stdio);
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
    let first = servers[0].handle(request.clone(), &ctx).unwrap();
    let second = servers[1].handle(request, &ctx).unwrap();
    assert_eq!(first["signature"], second["signature"]);
    assert_eq!(
        first["signer"].as_str(),
        Some(hex::encode(NodeKeypair::from_seed([11u8; 32]).public_key()).as_str())
    );
}

/// BF-S5-002 golden vector: full-block `gasUsedRatio` is `"1.0000"`,
/// byte-identical across N=3 signed servers.
#[test]
fn fee_history_full_block_golden_vector_is_byte_identical_across_three_nodes() {
    let identity = NodeKeypair::from_seed([11u8; 32]);
    let request = json!({"jsonrpc":"2.0","id":99,"method":"tools/call",
                         "params":{"name":"fee_history","arguments":{"blocks":1}}});
    let mut encoded: Vec<Vec<u8>> = Vec::new();
    for _ in 0..3 {
        let backend: Arc<dyn McpBackend> = Arc::new(MockBackend::full_block());
        let server = McpServer::new(backend, identity.clone());
        let ctx = RequestCtx::new(TransportKind::Stdio);
        let response = server.handle(request.clone(), &ctx).expect("response");
        strangecoin_mcp::signing::verify_envelope(&response).expect("signed envelope verifies");
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("canonical tool text");
        let output: serde_json::Value = serde_json::from_str(text).expect("tool JSON");
        assert_eq!(
            output["gasUsedRatio"],
            json!(["1.0000"]),
            "full block must be 1.0000 (BF-S5-002)"
        );
        encoded.push(serde_json::to_vec(&response).expect("encodes"));
    }
    assert_eq!(encoded[0], encoded[1]);
    assert_eq!(encoded[1], encoded[2]);
}

/// BF-S5-003: missing heights are zero-padded so all arrays stay parallel to
/// `[oldestBlock..=newest]`; N=3 signed servers must agree byte-for-byte.
#[test]
fn fee_history_missing_height_is_zero_padded_and_byte_identical_across_three_nodes() {
    let identity = NodeKeypair::from_seed([11u8; 32]);
    let request = json!({"jsonrpc":"2.0","id":100,"method":"tools/call",
                         "params":{"name":"fee_history","arguments":{"blocks":4,"percentiles":[50,75]}}});
    let mut encoded: Vec<Vec<u8>> = Vec::new();
    for _ in 0..3 {
        let backend: Arc<dyn McpBackend> = Arc::new(MockBackend::gapped());
        let server = McpServer::new(backend, identity.clone());
        let ctx = RequestCtx::new(TransportKind::Stdio);
        let response = server.handle(request.clone(), &ctx).expect("response");
        strangecoin_mcp::signing::verify_envelope(&response).expect("signed envelope verifies");
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("canonical tool text");
        let output: serde_json::Value = serde_json::from_str(text).expect("tool JSON");
        assert_eq!(output["oldestBlock"], 0);
        assert_eq!(output["nextCursor"], serde_json::Value::Null);
        let bases = output["baseFeePerGas"].as_array().expect("base fees");
        let ratios = output["gasUsedRatio"].as_array().expect("ratios");
        let rewards = output["reward"].as_array().expect("rewards");
        assert_eq!(bases.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(ratios.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(rewards.len(), 4, "one row per height (BF-S5-003)");
        assert_eq!(bases[1], json!(0), "absent height base fee is zero");
        assert_eq!(ratios[1], json!("0.0000"), "absent height ratio is 0.0000");
        assert_eq!(rewards[1], json!([0, 0]), "absent height rewards are zero");
        assert_eq!(bases[0], json!(512), "height 0 row is intact");
        assert_eq!(bases[2], json!(514), "height 2 after the gap is intact");
        assert_eq!(bases[3], json!(515), "tip row is intact");
        assert_eq!(rewards[0].as_array().unwrap().len(), 2);
        encoded.push(serde_json::to_vec(&response).expect("encodes"));
    }
    assert_eq!(encoded[0], encoded[1]);
    assert_eq!(encoded[1], encoded[2]);
}
