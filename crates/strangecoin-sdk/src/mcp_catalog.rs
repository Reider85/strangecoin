// Generated from crates/strangecoin-mcp registry.
// Regenerate: cargo run -p strangecoin-sdk --example mcp_catalog_codegen --features codegen
// DO NOT edit by hand.

pub const MCP_CATALOG_VERSION: u8 = 1;
pub const MCP_TOOL_NAMES: [&str; 11] = [
    "get_block",
    "get_balance",
    "get_nonce",
    "submit_tx",
    "call_contract",
    "estimate_fee",
    "subscribe_events",
    "fee_history",
    "get_userop_status",
    "paymaster_quote",
    "submit_userop",
];
pub const MCP_RESOURCE_URIS: [&str; 7] = [
    "chain://tip",
    "chain://block/{height_or_hash}",
    "chain://tx/{txid}",
    "chain://contract/{address}",
    "chain://fees",
    "chain://userop/{hash}",
    "chain://paymaster/{address}",
];
pub fn tool_required(name: &str) -> &'static [&'static str] {
    match name {
        "get_block" => &[],
        "get_balance" => &["address"],
        "get_nonce" => &["address"],
        "submit_tx" => &["signed_tx_bytes", "session_token"],
        "call_contract" => &["address", "method", "args"],
        "estimate_fee" => &[],
        "subscribe_events" => &[],
        "fee_history" => &[],
        "get_userop_status" => &["hash"],
        "paymaster_quote" => &["agent", "op"],
        "submit_userop" => &["user_op", "session_token"],
        _ => &[],
    }
}
