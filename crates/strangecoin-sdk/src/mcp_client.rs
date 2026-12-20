//! AI-P05 MCP client helpers (ADR-0029 wire, spec 2024-11-05).
//!
//! Two transports are supported, both without pulling `reqwest` into the
//! workspace (FBP-2 of `docs/spec/sdk.md`):
//!
//! - [`McpClient`] — newline-delimited JSON-RPC over any
//!   `AsyncRead + AsyncWrite` (stdio in production, `tokio::io::duplex` in
//!   tests).
//! - [`McpHttpClient`] — Noise-XX session over `POST /mcp/handshake` plus
//!   encrypted `POST /mcp`, hand-rolled HTTP/1.1 over `TcpStream`.
//!
//! Every response is authenticated with `strangecoin_mcp::signing::verify_envelope`
//! before it is unwrapped: an unsigned or tampered response is a typed error,
//! never trusted tool output (V-43). No clock, RNG or network jitter enters
//! the result values.

use std::net::SocketAddr;

use base64::Engine;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use strangecoin_mcp::auth::initiator;
use strangecoin_mcp::signing::verify_envelope;
use strangecoin_mcp::MAX_MESSAGE_BYTES;
use strangecoin_net::{NodeId, NodeKeypair, NoiseTransport};

use crate::error::{Result, SdkError};

macro_rules! catalog_methods {
    () => {
        pub async fn tool_get_block(
            &mut self,
            height: Option<u64>,
            hash: Option<&str>,
        ) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::get_block(height, hash)?;
            self.tool(name, args).await
        }

        pub async fn tool_get_balance(&mut self, address: &str) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::get_balance(address)?;
            self.tool(name, args).await
        }

        pub async fn tool_get_nonce(&mut self, address: &str) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::get_nonce(address)?;
            self.tool(name, args).await
        }

        pub async fn tool_submit_tx(
            &mut self,
            signed_tx_bytes: &str,
            session_token: &str,
        ) -> Result<Value> {
            let (name, args) =
                crate::mcp_catalog_helpers::submit_tx(signed_tx_bytes, session_token)?;
            self.tool(name, args).await
        }

        pub async fn tool_call_contract(
            &mut self,
            address: &str,
            method: &str,
            args: Value,
            calldata: Option<&str>,
        ) -> Result<Value> {
            let (name, args) =
                crate::mcp_catalog_helpers::call_contract(address, method, args, calldata)?;
            self.tool(name, args).await
        }

        pub async fn tool_estimate_fee(&mut self, tx: Value) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::estimate_fee(tx)?;
            self.tool(name, args).await
        }

        pub async fn tool_subscribe_events(
            &mut self,
            filter: Value,
            from_height: u64,
            cursor: Option<u64>,
            limit: Option<u64>,
        ) -> Result<Value> {
            let (name, args) =
                crate::mcp_catalog_helpers::subscribe_events(filter, from_height, cursor, limit)?;
            self.tool(name, args).await
        }

        pub async fn resource_tip(&mut self) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("tip", None)?;
            self.read_resource(&uri).await
        }

        pub async fn resource_block(&mut self, id: &str) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("block", Some(id))?;
            self.read_resource(&uri).await
        }

        pub async fn resource_tx(&mut self, txid: &str) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("tx", Some(txid))?;
            self.read_resource(&uri).await
        }

        pub async fn resource_contract(&mut self, address: &str) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("contract", Some(address))?;
            self.read_resource(&uri).await
        }

        // S5-mcp-P01 economy surface (catalog-derived names/URIs only).
        pub async fn tool_fee_history(
            &mut self,
            blocks: u64,
            cursor: Option<&str>,
            limit: Option<u64>,
        ) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::fee_history(blocks, cursor, limit)?;
            self.tool(name, args).await
        }

        pub async fn tool_get_userop_status(&mut self, hash: &str) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::get_userop_status(hash)?;
            self.tool(name, args).await
        }

        pub async fn tool_paymaster_quote(&mut self, agent: &str, op: &str) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::paymaster_quote(agent, op)?;
            self.tool(name, args).await
        }

        pub async fn tool_submit_userop(
            &mut self,
            user_op: &str,
            session_token: &str,
        ) -> Result<Value> {
            let (name, args) = crate::mcp_catalog_helpers::submit_userop(user_op, session_token)?;
            self.tool(name, args).await
        }

        pub async fn resource_fees(&mut self) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("fees", None)?;
            self.read_resource(&uri).await
        }

        pub async fn resource_userop(&mut self, hash: &str) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("userop", Some(hash))?;
            self.read_resource(&uri).await
        }

        pub async fn resource_paymaster(&mut self, address: &str) -> Result<String> {
            let uri = crate::mcp_catalog_helpers::resource_uri("paymaster", Some(address))?;
            self.read_resource(&uri).await
        }
    };
}

const B64: base64::engine::general_purpose::GeneralPurpose =
    base64::engine::general_purpose::STANDARD;

/// Unwrap a signed MCP JSON-RPC response, verifying the Ed25519 envelope
/// first. JSON-RPC/tool errors stay visible as typed SDK errors.
fn unpack_signed_response(response: &Value) -> Result<Value> {
    verify_envelope(response).map_err(|err| SdkError::Mcp(format!("signature: {err}")))?;
    if let Some(error) = response.get("error") {
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(-32603);
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("mcp error")
            .to_string();
        return Err(SdkError::Rpc { code, message });
    }
    Ok(response.get("result").cloned().unwrap_or(Value::Null))
}

/// Extract the JSON object carried in `content[0].text` of a `tools/call`
/// result. MCP 2024-11-05 has no structured-content field, so the canonical
/// payload rides as text (ADR-0029). A tool result with `isError = true` is a
/// typed error, not silently accepted data.
pub fn tool_output(call_result: &Value) -> Result<Value> {
    if call_result.get("isError").and_then(Value::as_bool) == Some(true) {
        let text = call_result
            .get("content")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("tool failed")
            .to_string();
        return Err(SdkError::Mcp(text));
    }
    let text = call_result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .ok_or_else(|| SdkError::Mcp("tool result has no text content".into()))?;
    serde_json::from_str(text).map_err(SdkError::Json)
}

/// stdio JSON-RPC client over a duplex stream.
pub struct McpClient<S> {
    stream: S,
    next_id: u64,
    expected_signer: Option<String>,
}

impl<S> McpClient<S>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            next_id: 1,
            expected_signer: None,
        }
    }

    /// Bind responses to a known Ed25519 signer (`node_id = blake3(signer)`).
    /// The hex value is the node id advertised by the Noise handshake.
    pub fn expect_node_id(mut self, node_id_hex: &str) -> Self {
        self.expected_signer = Some(node_id_hex.to_string());
        self
    }

    async fn send_line(&mut self, value: &Value) -> Result<()> {
        let bytes = serde_json::to_vec(value)?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(SdkError::Mcp("request exceeds message cap".into()));
        }
        self.stream.write_all(&bytes).await?;
        self.stream.write_all(b"\n").await?;
        self.stream.flush().await?;
        Ok(())
    }

    async fn read_line(&mut self) -> Result<Value> {
        let mut lines = BufReader::new(&mut self.stream).lines();
        let line = lines
            .next_line()
            .await?
            .ok_or_else(|| SdkError::Mcp("stdio closed by server".into()))?;
        if line.len() > MAX_MESSAGE_BYTES {
            return Err(SdkError::Mcp("response exceeds message cap".into()));
        }
        Ok(serde_json::from_str(&line)?)
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let request = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.send_line(&request).await?;
        let response = self.read_line().await?;
        if let Some(expected) = &self.expected_signer {
            let signer = response
                .get("signer")
                .and_then(Value::as_str)
                .ok_or_else(|| SdkError::Mcp("response has no signer".into()))?;
            let bytes = hex::decode(signer)?;
            let node_id = blake3::hash(&bytes).to_hex().to_string();
            if node_id != *expected {
                return Err(SdkError::Mcp(
                    "response signer does not match node_id".into(),
                ));
            }
        }
        unpack_signed_response(&response)
    }

    pub async fn tools(&mut self) -> Result<Vec<String>> {
        let result = self.call("tools/list", json!({})).await?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| SdkError::Mcp("tools/list returned no tools".into()))?;
        tools
            .iter()
            .map(|tool| {
                tool.get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| SdkError::Mcp("tool has no name".into()))
            })
            .collect()
    }

    pub async fn tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let result = self
            .call("tools/call", json!({ "name": name, "arguments": args }))
            .await?;
        tool_output(&result)
    }

    pub async fn get_balance(&mut self, address: &str) -> Result<Value> {
        self.tool_get_balance(address).await
    }

    catalog_methods!();

    pub async fn read_resource(&mut self, uri: &str) -> Result<String> {
        let result = self.call("resources/read", json!({ "uri": uri })).await?;
        result
            .get("contents")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| SdkError::Mcp("resource has no text".into()))
    }

    pub async fn shutdown(&mut self) -> Result<()> {
        let _ = self.call("shutdown", json!({})).await?;
        Ok(())
    }
}

/// HTTP+SSE client. One in-flight RPC per session (ADR-0029 §4.2): the
/// client serialises calls with a mutex and never opens a second session for
/// ordinary requests.
pub struct McpHttpClient {
    http: SocketAddr,
    session: String,
    transport: NoiseTransport,
    next_id: u64,
}

impl McpHttpClient {
    /// Perform the three-message Noise-XX handshake over `POST /mcp/handshake`
    /// and bind the peer identity from round 3.
    pub async fn connect(http: SocketAddr, identity: &NodeKeypair) -> Result<Self> {
        let mut handshake =
            initiator(identity).map_err(|err| SdkError::Mcp(format!("noise initiator: {err}")))?;
        let msg1 = handshake
            .first_message()
            .map_err(|err| SdkError::Mcp(format!("handshake msg1: {err}")))?;
        let first: Value = post_json(
            http,
            "/mcp/handshake",
            &[],
            &json!({
                "round": 1,
                "message": B64.encode(msg1),
                "kind": "rpc",
            }),
        )
        .await?;
        let handshake_id = first
            .get("handshake_id")
            .and_then(Value::as_str)
            .ok_or_else(|| SdkError::Mcp("handshake response has no id".into()))?
            .to_string();
        let msg2 = decode_b64_field(&first, "message")?;
        let msg3 = handshake
            .accept(&msg2)
            .map_err(|err| SdkError::Mcp(format!("handshake msg3: {err}")))?;
        let third: Value = post_json(
            http,
            "/mcp/handshake",
            &[],
            &json!({
                "round": 3,
                "handshake_id": handshake_id,
                "message": B64.encode(msg3),
            }),
        )
        .await?;
        let session = third
            .get("session")
            .and_then(Value::as_str)
            .ok_or_else(|| SdkError::Mcp("handshake response has no session".into()))?
            .to_string();
        let (transport, peer): (NoiseTransport, NodeId) = handshake
            .finish()
            .map_err(|err| SdkError::Mcp(format!("noise finish: {err}")))?;
        if let Some(advertised) = third.get("node_id").and_then(Value::as_str) {
            if advertised != hex::encode(peer.as_bytes()) {
                return Err(SdkError::Mcp("handshake node_id mismatch".into()));
            }
        }
        Ok(Self {
            http,
            session,
            transport,
            next_id: 1,
        })
    }

    pub fn session(&self) -> &str {
        &self.session
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let request = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        let mut frame = vec![0u8; request.len() + 1024];
        let written = self
            .transport
            .encrypt(&request, &mut frame)
            .map_err(|err| SdkError::Mcp(format!("noise encrypt: {err}")))?;
        let body = B64.encode(&frame[..written]);
        let header = ("X-Mcp-Session", self.session.as_str());
        let response_text: Value =
            post_json_raw(self.http, "/mcp", &[header], body.as_bytes()).await?;
        let ciphertext = decode_b64_text(&response_text)?;
        let mut plaintext = vec![0u8; ciphertext.len() + 1024];
        let plain_len = self
            .transport
            .decrypt(&ciphertext, &mut plaintext)
            .map_err(|err| SdkError::Mcp(format!("noise decrypt: {err}")))?;
        let envelope: Value = serde_json::from_slice(&plaintext[..plain_len])?;
        unpack_signed_response(&envelope)
    }

    pub async fn tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let result = self
            .call("tools/call", json!({ "name": name, "arguments": args }))
            .await?;
        tool_output(&result)
    }

    pub async fn get_balance(&mut self, address: &str) -> Result<Value> {
        self.tool_get_balance(address).await
    }

    catalog_methods!();

    pub async fn read_resource(&mut self, uri: &str) -> Result<String> {
        let result = self.call("resources/read", json!({ "uri": uri })).await?;
        result
            .get("contents")
            .and_then(Value::as_array)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| SdkError::Mcp("resource has no text".into()))
    }
}

fn decode_b64_field(value: &Value, field: &str) -> Result<Vec<u8>> {
    let text = value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| SdkError::Mcp(format!("missing `{field}`")))?;
    B64.decode(text)
        .map_err(|err| SdkError::Mcp(format!("bad `{field}` base64: {err}")))
}

fn decode_b64_text(value: &Value) -> Result<Vec<u8>> {
    let text = value
        .as_str()
        .ok_or_else(|| SdkError::Mcp("response body is not base64 text".into()))?;
    B64.decode(text)
        .map_err(|err| SdkError::Mcp(format!("bad response base64: {err}")))
}

async fn post_json(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    payload: &Value,
) -> Result<Value> {
    let body = serde_json::to_vec(payload)?;
    post_bytes(addr, path, headers, &body, "application/json").await
}

async fn post_json_raw(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Result<Value> {
    post_bytes(addr, path, headers, body, "text/plain").await
}

async fn post_bytes(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    content_type: &str,
) -> Result<Value> {
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    let mut bytes = request.into_bytes();
    bytes.extend_from_slice(body);

    let mut stream = TcpStream::connect(addr).await?;
    stream.write_all(&bytes).await?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;

    let split = find_bytes(&raw, b"\r\n\r\n")
        .ok_or_else(|| SdkError::Mcp("http response has no header terminator".into()))?;
    let status_line = std::str::from_utf8(&raw[..split.min(128)])
        .map_err(|_| SdkError::Mcp("http status line is not utf8".into()))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    // axum answers JSON for handshake errors and plain base64 text for a
    // successful `POST /mcp`; both are handled by the caller of this helper.
    let body = raw[split + 4..].to_vec();
    if status >= 400 {
        let message = String::from_utf8_lossy(&body).to_string();
        return Err(SdkError::Mcp(format!("http {status}: {message}")));
    }
    let text = String::from_utf8(body).map_err(|_| SdkError::Mcp("body is not utf8".into()))?;
    let trimmed = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return Ok(value);
    }
    Ok(Value::String(trimmed.to_string()))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
