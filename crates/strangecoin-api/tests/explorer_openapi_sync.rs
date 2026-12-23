#![cfg(feature = "explorer")]

//! CI gate: `docs/spec/explorer_api.yaml` must stay in sync with code.
//! Run with `cargo test -p strangecoin-api --features explorer --test explorer_openapi_sync`.

use strangecoin_api::explorer::ROUTES;

const SPEC: &str = include_str!("../../../docs/spec/explorer_api.yaml");

/// Top-level `paths:` keys, quoted or plain, in document order.
fn documented_paths(spec: &str) -> Vec<String> {
    let mut in_paths = false;
    let mut paths = Vec::new();
    for line in spec.lines() {
        if line.starts_with("paths:") {
            in_paths = true;
            continue;
        }
        if in_paths && !line.starts_with(' ') && !line.trim().is_empty() {
            in_paths = false;
        }
        if in_paths
            && line.starts_with("  ")
            && !line.starts_with("    ")
            && line.trim_end().ends_with(':')
        {
            let key = line.trim().trim_end_matches(':').trim_matches('"');
            if key.starts_with('/') {
                paths.push(key.to_string());
            }
        }
    }
    paths
}

#[test]
fn every_code_route_is_documented_and_vice_versa() {
    let documented = documented_paths(SPEC);
    for (path, method) in ROUTES {
        assert!(
            documented.contains(&path.to_string()),
            "route `{path}` is missing from explorer_api.yaml"
        );
        let marker = format!("  \"{path}\":");
        let plain_marker = format!("  {path}:");
        let start = SPEC
            .find(&marker)
            .or_else(|| SPEC.find(&plain_marker))
            .unwrap_or_else(|| panic!("path key `{path}` is missing"));
        let tail = &SPEC[start..];
        assert!(
            tail.lines()
                .take_while(|line| line.is_empty() || line.starts_with(' '))
                .any(|line| line.trim() == format!("{}:", method.to_lowercase())),
            "`{method} {path}` has no documented operation"
        );
    }
    assert_eq!(
        documented.len(),
        ROUTES.len(),
        "explorer_api.yaml has undocumented paths: {documented:?}"
    );
}

#[test]
fn tx_kind_enum_documents_every_emitted_kind() {
    let tx_summary = SPEC
        .split("    TxSummary:")
        .nth(1)
        .expect("TxSummary schema in explorer_api.yaml");
    let kind_line = tx_summary
        .lines()
        .find(|line| line.contains("kind:"))
        .expect("TxSummary.kind in explorer_api.yaml");
    for kind in [
        "transfer",
        "create",
        "call",
        "sealed",
        "reveal",
        "validator_deposit",
    ] {
        assert!(
            kind_line.contains(kind),
            "kind `{kind}` is missing from explorer_api.yaml TxSummary.kind enum"
        );
    }
}

#[test]
fn every_query_parameter_used_by_handlers_is_documented() {
    for name in [
        "cursor",
        "limit",
        "q",
        "contract",
        "topic",
        "from_block",
        "to_block",
        "data",
        "input",
        "gas",
        "agent",
    ] {
        assert!(
            SPEC.contains(&format!("name: {name}")),
            "query parameter `{name}` is missing from explorer_api.yaml"
        );
    }
}
