// Generated from crates/strangecoin-mcp registry.
// Regenerate: cargo run -p strangecoin-sdk --example mcp_catalog_codegen --features codegen
// DO NOT edit by hand.

pub const MCP_CATALOG_VERSION: u8 = 1;
pub const MCP_TOOL_NAMES: [&str; 7] = [
    "get_block",
    "get_balance",
    "get_nonce",
    "submit_tx",
    "call_contract",
    "estimate_fee",
    "subscribe_events",
];
pub const MCP_RESOURCE_URIS: [&str; 4] = [
    "chain://tip",
    "chain://block/{height_or_hash}",
    "chain://tx/{txid}",
    "chain://contract/{address}",
];
pub fn tool_required(name: &str) -> &'static [&'static str] {
    match name {
        "get_block" => &[],
        "get_balance" => &["address"],
        "get_nonce" => &["address"],
        "submit_tx" => &["signed_tx_bytes", "session_token"],
        "call_contract" => &["address", "method", "args"],
        "estimate_fee" => &["tx"],
        "subscribe_events" => &[],
        _ => &[],
    }
}
