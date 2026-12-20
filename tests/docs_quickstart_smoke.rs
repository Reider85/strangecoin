//! S4-ui-P03: proves the Agent-quickstart `mcp.json` snippet from
//! `docs/agents/cookbook.md` actually works against a fresh devnet chain.
//!
//! `docs-site/check_snippets.py` proves the docs-site copy is byte-identical
//! to this source; this test proves the source itself spawns the real
//! `strangecoin --mcp-stdio` binary and exposes the 7 catalogued tools.

#![cfg(feature = "mcp")]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::Duration;

use serde_json::Value;
use strangecoin::test_support::TestDir;

fn cookbook_snippet() -> Value {
    let text = include_str!("../docs/agents/cookbook.md");
    let start = text.find("```json").expect("cookbook has a json snippet") + 7;
    let rest = &text[start..];
    let end = rest.find("```").expect("snippet terminator");
    serde_json::from_str(&rest[..end]).expect("cookbook snippet is valid json")
}

fn catalog_tool_names() -> Vec<String> {
    let catalog: Value = serde_json::from_str(include_str!("../sdk/catalog/catalog.json")).unwrap();
    let mut names: Vec<String> = catalog["tools"]
        .as_array()
        .expect("catalog tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_string())
        .collect();
    names.sort();
    names
}

fn send(stdin: &mut std::process::ChildStdin, request: &Value) {
    let mut line = serde_json::to_vec(request).expect("request serializes");
    line.push(b'\n');
    stdin.write_all(&line).expect("write request");
    stdin.flush().expect("flush request");
}

fn response(reader: &mut BufReader<std::process::ChildStdout>) -> Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("mcp read");
    assert!(!line.is_empty(), "mcp server closed stdout");
    serde_json::from_str(line.trim())
        .unwrap_or_else(|err| panic!("invalid json response `{line}`: {err}"))
}

#[test]
fn cookbook_mcp_json_works_against_devnet() {
    let dir = TestDir::new("docs_quickstart_mcp");
    let snippet = cookbook_snippet();
    let entry = &snippet["mcpServers"]["strangecoin"];
    assert_eq!(entry["command"], "strangecoin");
    let args = entry["args"].as_array().expect("args array");
    assert!(args.iter().any(|arg| arg.as_str() == Some("--mcp-stdio")));

    let mut command = Command::new(env!("CARGO_BIN_EXE_strangecoin"));
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str().expect("string arg");
        if arg == "--mcp-data-dir" {
            command.arg("--mcp-data-dir").arg(dir.path());
            index += 2;
        } else {
            command.arg(arg);
            index += 1;
        }
    }
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn strangecoin --mcp-stdio");

    let watchdog = Arc::new(Mutex::new(Some(child)));
    {
        let watched = Arc::clone(&watchdog);
        std::thread::spawn(move || {
            sleep(Duration::from_secs(30));
            if let Ok(mut guard) = watched.lock() {
                if let Some(child) = guard.as_mut() {
                    let _ = child.kill();
                }
            }
        });
    }
    let mut child = watchdog.lock().unwrap().take().expect("child");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));

    let initialize = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                   "clientInfo": {"name": "docs-quickstart-smoke", "version": "0"}}
    });
    send(&mut stdin, &initialize);
    let init = response(&mut reader);
    assert_eq!(init["jsonrpc"], "2.0");
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

    send(
        &mut stdin,
        &serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    send(
        &mut stdin,
        &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let tools = response(&mut reader);
    let mut actual: Vec<String> = tools["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_string())
        .collect();
    actual.sort();
    assert_eq!(actual, catalog_tool_names());
    assert_eq!(actual.len(), 11, "7 baseline + 4 Stage 5 economy tools");

    let _ = child.kill();
    let _ = child.wait();
}
