//! AI-P09: regenerate the typed MCP catalogs from the `strangecoin-mcp`
//! registry — the single source of truth for the current tool/resource set.
//! Committed outputs must be byte-identical after regeneration (CI gate).

use std::fs;
use std::path::Path;

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tool_names = strangecoin_mcp::tools::names();
    let tool_schemas = strangecoin_mcp::tools::schemas();
    let resources = strangecoin_mcp::resources::list();
    let resource_uris: Vec<String> = resources
        .iter()
        .map(|entry| {
            entry
                .get("uri")
                .and_then(|value| value.as_str())
                .expect("resource entry must carry a uri")
                .to_string()
        })
        .collect();

    let tools: Vec<serde_json::Value> = tool_names
        .iter()
        .zip(tool_schemas.iter())
        .map(|(name, schema)| {
            let required = schema
                .get("inputSchema")
                .and_then(|value| value.get("required"))
                .cloned()
                .unwrap_or(serde_json::Value::Array(Vec::new()));
            serde_json::json!({
                "name": name,
                "required": required,
                "inputSchema": schema.get("inputSchema").cloned().unwrap_or_default(),
            })
        })
        .collect();
    let catalog = serde_json::json!({
        "version": 1,
        "source": "crates/strangecoin-mcp",
        "tools": tools,
        "resources": resources,
    });
    let catalog_text = format!("{}\n", serde_json::to_string_pretty(&catalog)?);

    let tool_name_list = tool_names
        .iter()
        .map(|name| format!("    {},", quote(name)))
        .collect::<Vec<_>>()
        .join("\n");
    let resource_uri_list = resource_uris
        .iter()
        .map(|uri| format!("    {},", quote(uri)))
        .collect::<Vec<_>>()
        .join("\n");
    let required_pairs = tool_names
        .iter()
        .zip(tools.iter())
        .map(|(name, tool)| {
            let values: Vec<String> = tool
                .get("required")
                .and_then(|value| value.as_array())
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str())
                .map(quote)
                .collect();
            format!("    {} => &[{}],", quote(name), values.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n");

    let header = "// Generated from crates/strangecoin-mcp registry.\n\
                  // Regenerate: cargo run -p strangecoin-sdk --example mcp_catalog_codegen --features codegen\n\
                  // DO NOT edit by hand.\n\n";

    let rust = format!(
        "{header}pub const MCP_CATALOG_VERSION: u8 = 1;\n\
         pub const MCP_TOOL_NAMES: [&str; {tool_count}] = [\n{tool_name_list}\n];\n\
         pub const MCP_RESOURCE_URIS: [&str; {resource_count}] = [\n{resource_uri_list}\n];\n\
         pub fn tool_required(name: &str) -> &'static [&'static str] {{\n\
         \x20   match name {{\n{required_pairs}\n\
         \x20       _ => &[],\n\
         \x20   }}\n}}\n",
        tool_count = tool_names.len(),
        resource_count = resource_uris.len(),
    );
    let ts = format!(
        "{header}export const MCP_CATALOG_VERSION = 1;\n\
         export const MCP_TOOL_NAMES = [\n{tool_name_list}\n] as const;\n\
         export type McpToolName = (typeof MCP_TOOL_NAMES)[number];\n\
         export const MCP_RESOURCE_URIS = [\n{resource_uri_list}\n] as const;\n\
         export const MCP_TOOL_REQUIRED: Record<string, readonly string[]> = {{\n\
         {required_pairs_ts}\n}};\n",
        required_pairs_ts = tool_names
            .iter()
            .zip(tools.iter())
            .map(|(name, tool)| {
                let values: Vec<String> = tool
                    .get("required")
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str())
                    .map(quote)
                    .collect();
                format!("  {}: [{}],", quote(name), values.join(", "))
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let python_header = header.replace("// ", "# ");
    let python = format!(
        "{python_header}MCP_CATALOG_VERSION = 1\n\
         MCP_TOOL_NAMES = (\n{tool_name_list_py}\n)\n\
         MCP_RESOURCE_URIS = (\n{resource_uri_list_py}\n)\n\
         MCP_TOOL_REQUIRED = {{\n{required_pairs_py}\n}}\n",
        tool_name_list_py = tool_names
            .iter()
            .map(|name| format!("    {},", quote(name)))
            .collect::<Vec<_>>()
            .join("\n"),
        resource_uri_list_py = resource_uris
            .iter()
            .map(|uri| format!("    {},", quote(uri)))
            .collect::<Vec<_>>()
            .join("\n"),
        required_pairs_py = tool_names
            .iter()
            .zip(tools.iter())
            .map(|(name, tool)| {
                let values: Vec<String> = tool
                    .get("required")
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str())
                    .map(quote)
                    .collect();
                let suffix = if values.len() == 1 { "," } else { "" };
                format!("    {}: ({}{}),", quote(name), values.join(", "), suffix)
            })
            .collect::<Vec<_>>()
            .join("\n"),
    );

    let outputs = [
        (root.join("src/mcp_catalog.rs"), rust.as_bytes()),
        (
            root.join("../../sdk/catalog/catalog.json"),
            catalog_text.as_bytes(),
        ),
        (
            root.join("../../sdk/typescript/src/generated/mcp_catalog.ts"),
            ts.as_bytes(),
        ),
        (
            root.join("../../sdk/python/strangecoin_sdk/generated/mcp_catalog.py"),
            python.as_bytes(),
        ),
    ];
    for (path, bytes) in outputs {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, bytes)?;
        if path.ends_with("mcp_catalog.rs") {
            let status = std::process::Command::new("rustfmt")
                .arg(&path)
                .status()
                .expect("rustfmt must be available (rustup component)");
            assert!(status.success(), "rustfmt failed on generated Rust catalog");
        }
        println!("wrote {}", path.display());
    }
    Ok(())
}
