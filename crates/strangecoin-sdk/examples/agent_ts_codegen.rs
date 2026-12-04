//! AI-P05 / ADR-0028 Amendment B: regenerate the single committed TypeScript
//! bindings file from the canonical Rust shapes. npm users need no Rust
//! toolchain — the generated file is checked into `sdk/typescript/`.
//!
//! `cargo run -p strangecoin-sdk --example agent_ts_codegen --features ts`

use std::error::Error;
use std::path::Path;

use strangecoin_sdk::agent_types::{
    AgentActivityItem, AgentBalance, AgentInfo, AgentQuote, BatchedTransfer,
};
use ts_rs::TS;

fn main() -> Result<(), Box<dyn Error>> {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/typescript/src/generated");
    std::fs::create_dir_all(&out)?;
    let cfg = ts_rs::Config::new().with_large_int("number");
    let mut bindings = String::from(
        "// Generated from crates/strangecoin-sdk/src/agent_types.rs via `ts-rs`.\n\
         // Regenerate with: cargo run -p strangecoin-sdk --example agent_ts_codegen --features ts\n\
         // DO NOT edit by hand — the Rust types are the single source of truth.\n\n",
    );
    bindings.push_str(&AgentInfo::export_to_string(&cfg)?);
    bindings.push('\n');
    bindings.push_str(&AgentBalance::export_to_string(&cfg)?);
    bindings.push('\n');
    bindings.push_str(&AgentQuote::export_to_string(&cfg)?);
    bindings.push('\n');
    bindings.push_str(&AgentActivityItem::export_to_string(&cfg)?);
    bindings.push('\n');
    bindings.push_str(&BatchedTransfer::export_to_string(&cfg)?);
    let target = out.join("types.ts");
    std::fs::write(&target, bindings)?;
    println!("wrote {}", target.display());
    Ok(())
}
