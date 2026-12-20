//! AI-P09 gate: committed SDK catalogs must match the `strangecoin-mcp`
//! registry exactly (codegen single source of truth).

use serde_json::Value;

use strangecoin_mcp::{resources, tools};
use strangecoin_sdk::mcp_catalog::{MCP_CATALOG_VERSION, MCP_RESOURCE_URIS, MCP_TOOL_NAMES};

const CATALOG: &str = include_str!("../../../sdk/catalog/catalog.json");
const TS: &str = include_str!("../../../sdk/typescript/src/generated/mcp_catalog.ts");
const PY: &str = include_str!("../../../sdk/python/strangecoin_sdk/generated/mcp_catalog.py");

#[test]
fn generated_catalogs_match_the_mcp_registry() {
    let names = tools::names();
    assert_eq!(MCP_TOOL_NAMES.as_slice(), names.as_slice());
    let uris: Vec<String> = resources::list()
        .iter()
        .map(|entry| {
            entry
                .get("uri")
                .and_then(Value::as_str)
                .expect("resource uri")
                .to_string()
        })
        .collect();
    let uri_refs: Vec<&str> = uris.iter().map(String::as_str).collect();
    assert_eq!(MCP_RESOURCE_URIS.as_slice(), uri_refs.as_slice());
    assert_eq!(MCP_CATALOG_VERSION, 1);

    let catalog: Value = serde_json::from_str(CATALOG).expect("catalog json");
    assert_eq!(catalog.get("version").and_then(Value::as_u64), Some(1));
    assert_eq!(
        catalog.get("source").and_then(Value::as_str),
        Some("crates/strangecoin-mcp")
    );
    let catalog_names: Vec<&str> = catalog
        .get("tools")
        .and_then(Value::as_array)
        .expect("tools")
        .iter()
        .map(|tool| tool.get("name").and_then(Value::as_str).expect("tool name"))
        .collect();
    assert_eq!(catalog_names, names.as_slice());
    let catalog_uris: Vec<&str> = catalog
        .get("resources")
        .and_then(Value::as_array)
        .expect("resources")
        .iter()
        .map(|entry| entry.get("uri").and_then(Value::as_str).expect("uri"))
        .collect();
    assert_eq!(catalog_uris, uri_refs);

    for artifact in [CATALOG, TS, PY] {
        for name in names {
            assert!(
                artifact.contains(&format!("\"{name}\"")),
                "catalog artifact is missing tool `{name}`"
            );
        }
        for uri in &uris {
            assert!(
                artifact.contains(uri),
                "catalog artifact is missing resource `{uri}`"
            );
        }
    }
}

/// S5-mcp-P01 КГ: economy tool names must never be hand-written in SDK
/// helper/client sources — the generated catalog constants are the only
/// source of truth (ADR-0029 amendments 14/15).
#[test]
fn economy_tool_names_are_not_hand_written_in_sdk_helpers() {
    const ECONOMY_TOOLS: [&str; 4] = [
        "fee_history",
        "get_userop_status",
        "paymaster_quote",
        "submit_userop",
    ];
    const SDK_SOURCES: [(&str, &str); 2] = [
        (
            "mcp_catalog_helpers.rs",
            include_str!("../src/mcp_catalog_helpers.rs"),
        ),
        ("mcp_client.rs", include_str!("../src/mcp_client.rs")),
    ];
    for (file, source) in SDK_SOURCES {
        for name in ECONOMY_TOOLS {
            assert!(
                !source.contains(&format!("\"{name}\"")),
                "{file} has a manual `{name}` literal; use MCP_TOOL_NAMES instead"
            );
        }
    }
}

#[test]
fn generated_required_fields_match_tool_schemas() {
    let catalog: Value = serde_json::from_str(CATALOG).expect("catalog json");
    let schemas = tools::schemas();
    for (tool, schema) in catalog
        .get("tools")
        .and_then(Value::as_array)
        .expect("tools")
        .iter()
        .zip(schemas.iter())
    {
        let expected = schema
            .get("inputSchema")
            .and_then(|value| value.get("required"))
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        assert_eq!(tool.get("required"), Some(&expected));
    }
}
