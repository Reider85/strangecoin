use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

use crate::error::{Result, SdkError};

pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL: i64 = -32603;
pub const ERR_SIGNING_NOT_SUPPORTED: i64 = -32040;
pub const ERR_INVALID_TRANSACTION: i64 = -32041;
pub const ERR_TRANSACTION_REJECTED: i64 = -32042;
pub const ERR_NOT_FOUND: i64 = -32043;
pub const ERR_UNSUPPORTED: i64 = -32044;
pub const ERR_RATE_LIMITED: i64 = -32045;
pub const ERR_TOO_MANY_CONNECTIONS: i64 = -32046;
pub const ERR_SUBSCRIPTION: i64 = -32047;
pub const ERR_ACP_SESSION_REQUIRED: i64 = -32048;
pub const ERR_ACP_RELAY_UNAVAILABLE: i64 = -32049;
pub const ERR_ACP_REJECTED: i64 = -32050;
pub const ERR_ACP_PERMISSION: i64 = -32051;

#[derive(Clone, Debug)]
pub struct RpcClient {
    http_addr: SocketAddr,
    ws_addr: SocketAddr,
}

impl RpcClient {
    pub fn new(http_addr: SocketAddr, ws_addr: SocketAddr) -> Self {
        Self { http_addr, ws_addr }
    }

    pub fn http_addr(&self) -> SocketAddr {
        self.http_addr
    }

    pub fn ws_addr(&self) -> SocketAddr {
        self.ws_addr
    }

    /// Generic JSON-RPC call. Public since AI-P05: `AgentClient` and third
    /// parties need to reach methods added after S4-core-P03 without the SDK
    /// crate having to be republished for every new verb.
    pub async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.call_with_bearer(method, params, None).await
    }

    /// JSON-RPC call with an `Authorization: Bearer <token>` header (AI-P06:
    /// `agent_*` methods require a session capability token). The token is
    /// sent verbatim; no key material is logged.
    pub async fn call_with_bearer(
        &self,
        method: &str,
        params: Value,
        token: Option<&str>,
    ) -> Result<Value> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        })
        .to_string();
        let authorization = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "POST /rpc HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n{authorization}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            self.http_addr,
            payload.len(),
            payload
        );
        let mut stream = TcpStream::connect(self.http_addr).await?;
        stream.write_all(request.as_bytes()).await?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await?;
        let response = parse_http_body(&raw)?;
        if let Some(error) = response.get("error") {
            let code = error
                .get("code")
                .and_then(Value::as_i64)
                .unwrap_or(ERR_INTERNAL);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown rpc error")
                .to_string();
            return Err(SdkError::Rpc { code, message });
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn chain_id(&self) -> Result<u64> {
        quantity(&self.call("eth_chainId", json!([])).await?)
    }

    pub async fn block_number(&self) -> Result<u64> {
        quantity(&self.call("eth_blockNumber", json!([])).await?)
    }

    pub async fn gas_price(&self) -> Result<u64> {
        quantity(&self.call("eth_gasPrice", json!([])).await?)
    }

    pub async fn get_balance(&self, address: &str, tag: &str) -> Result<u64> {
        quantity(&self.call("eth_getBalance", json!([address, tag])).await?)
    }

    pub async fn get_transaction_count(&self, address: &str, tag: &str) -> Result<u64> {
        quantity(
            &self
                .call("eth_getTransactionCount", json!([address, tag]))
                .await?,
        )
    }

    pub async fn get_block_by_number(&self, tag: &str, full: bool) -> Result<Option<Value>> {
        optional(
            self.call("eth_getBlockByNumber", json!([tag, full]))
                .await?,
        )
    }

    pub async fn get_block_by_hash(&self, hash: &str, full: bool) -> Result<Option<Value>> {
        optional(self.call("eth_getBlockByHash", json!([hash, full])).await?)
    }

    pub async fn get_transaction_by_hash(&self, hash: &str) -> Result<Option<Value>> {
        optional(self.call("eth_getTransactionByHash", json!([hash])).await?)
    }

    pub async fn get_transaction_receipt(&self, hash: &str) -> Result<Option<Value>> {
        optional(
            self.call("eth_getTransactionReceipt", json!([hash]))
                .await?,
        )
    }

    pub async fn get_logs(&self, filter: Value) -> Result<Vec<Value>> {
        match self.call("eth_getLogs", json!([filter])).await? {
            Value::Array(items) => Ok(items),
            Value::Null => Ok(Vec::new()),
            other => Err(SdkError::InvalidResponse(format!(
                "eth_getLogs returned {}",
                other
            ))),
        }
    }

    pub async fn call_contract(&self, call: Value, tag: &str) -> Result<String> {
        let result = self.call("eth_call", json!([call, tag])).await?;
        result
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| SdkError::InvalidResponse("eth_call returned non-string".into()))
    }

    pub async fn get_code(&self, address: &str) -> Result<Vec<u8>> {
        let result = self.call("eth_getCode", json!([address])).await?;
        let text = result
            .as_str()
            .ok_or_else(|| SdkError::InvalidResponse("eth_getCode returned non-string".into()))?;
        decode_hex_data(text)
    }

    pub async fn get_storage_at(&self, address: &str, slot: &[u8; 32]) -> Result<Option<[u8; 32]>> {
        let slot_hex = format!("0x{}", hex::encode(slot));
        let result = self
            .call("eth_getStorageAt", json!([address, slot_hex]))
            .await?;
        if result.is_null() {
            return Ok(None);
        }
        let text = result.as_str().ok_or_else(|| {
            SdkError::InvalidResponse("eth_getStorageAt returned non-string".into())
        })?;
        let bytes = decode_hex_data(text)?;
        if bytes.len() != 32 {
            return Err(SdkError::InvalidResponse(format!(
                "eth_getStorageAt returned {} bytes",
                bytes.len()
            )));
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(Some(out))
    }

    pub async fn send_raw_transaction(&self, raw_hex: &str) -> Result<String> {
        let result = self
            .call("eth_sendRawTransaction", json!([raw_hex]))
            .await?;
        result.as_str().map(str::to_string).ok_or_else(|| {
            SdkError::InvalidResponse("sendRawTransaction returned non-string".into())
        })
    }

    pub async fn sc_get_tip(&self) -> Result<Option<Value>> {
        optional(self.call("sc_getTip", json!([])).await?)
    }

    pub async fn sc_get_validator_set(&self) -> Result<Value> {
        self.call("sc_getValidatorSet", json!([])).await
    }

    /// S5-core-P07: one recorded validator deposit (honest not-found).
    pub async fn sc_get_deposit(&self, validator: &str) -> Result<Value> {
        self.call("sc_getDeposit", json!([validator])).await
    }

    pub async fn sc_get_mempool(&self) -> Result<Vec<Value>> {
        match self.call("sc_getMempool", json!([])).await? {
            Value::Array(items) => Ok(items),
            Value::Null => Ok(Vec::new()),
            other => Err(SdkError::InvalidResponse(format!(
                "sc_getMempool returned {}",
                other
            ))),
        }
    }

    pub async fn sc_get_witness(&self, height: Value) -> Result<Value> {
        self.call("sc_getWitness", json!([height])).await
    }

    /// S4-core-P04: instant-mine `blocks` blocks on a local devnet.
    /// Regular nodes answer `-32044` (honest `Unsupported`).
    pub async fn sc_devnet_mine(&self, blocks: u64) -> Result<Value> {
        self.call("sc_devnetMine", json!([format!("0x{blocks:x}")]))
            .await
    }

    pub async fn subscribe(&self, kind: &str) -> Result<RpcSubscription> {
        let url = format!("ws://{}/ws", self.ws_addr);
        let (socket, _) = connect_async(url)
            .await
            .map_err(|err| SdkError::WebSocket(err.to_string()))?;
        let mut subscription = RpcSubscription {
            socket,
            id: String::new(),
        };
        subscription
            .socket
            .send(Message::Text(
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "eth_subscribe",
                    "params": [kind],
                })
                .to_string()
                .into(),
            ))
            .await
            .map_err(|err| SdkError::WebSocket(err.to_string()))?;
        let response = subscription.next_frame_json().await?;
        if let Some(error) = response.get("error") {
            let code = error
                .get("code")
                .and_then(Value::as_i64)
                .unwrap_or(ERR_SUBSCRIPTION);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("subscription failed")
                .to_string();
            return Err(SdkError::Rpc { code, message });
        }
        let id = response
            .get("result")
            .and_then(Value::as_str)
            .ok_or_else(|| SdkError::InvalidResponse("eth_subscribe returned no id".into()))?;
        subscription.id = id.to_string();
        Ok(subscription)
    }
}

pub struct RpcSubscription {
    socket: WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
    id: String,
}

impl RpcSubscription {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub async fn next(&mut self) -> Result<Value> {
        loop {
            let frame = self.next_frame_json().await?;
            let method = frame.get("method").and_then(Value::as_str);
            if method != Some("eth_subscription") {
                continue;
            }
            let params = frame
                .get("params")
                .ok_or_else(|| SdkError::InvalidResponse("notification without params".into()))?;
            let id = params
                .get("subscription")
                .and_then(Value::as_str)
                .ok_or_else(|| SdkError::InvalidResponse("notification without id".into()))?;
            if id == self.id {
                return Ok(params.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    pub async fn close(&mut self) -> Result<bool> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "eth_unsubscribe",
            "params": [self.id],
        })
        .to_string();
        self.socket
            .send(Message::Text(payload.into()))
            .await
            .map_err(|err| SdkError::WebSocket(err.to_string()))?;
        let response = self.next_frame_json().await?;
        Ok(response
            .get("result")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    async fn next_frame_json(&mut self) -> Result<Value> {
        loop {
            let message = tokio::time::timeout(Duration::from_secs(10), self.socket.next())
                .await
                .map_err(|_| SdkError::WebSocket("subscription timed out".into()))?
                .ok_or_else(|| SdkError::WebSocket("subscription closed".into()))?
                .map_err(|err| SdkError::WebSocket(err.to_string()))?;
            match message {
                Message::Text(text) => {
                    return serde_json::from_str(&text).map_err(SdkError::Json);
                }
                Message::Ping(payload) => {
                    self.socket
                        .send(Message::Pong(payload))
                        .await
                        .map_err(|err| SdkError::WebSocket(err.to_string()))?;
                }
                Message::Close(_) => {
                    return Err(SdkError::WebSocket("subscription closed by peer".into()));
                }
                _ => {}
            }
        }
    }
}

fn optional(value: Value) -> Result<Option<Value>> {
    if value.is_null() {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

fn quantity(value: &Value) -> Result<u64> {
    let text = value
        .as_str()
        .ok_or_else(|| SdkError::InvalidResponse("quantity is not a string".into()))?;
    let digits = text
        .strip_prefix("0x")
        .ok_or_else(|| SdkError::InvalidResponse("quantity has no 0x prefix".into()))?;
    u64::from_str_radix(digits, 16)
        .map_err(|_| SdkError::InvalidResponse(format!("invalid quantity `{text}`")))
}

fn decode_hex_data(text: &str) -> Result<Vec<u8>> {
    let digits = text.strip_prefix("0x").unwrap_or(text);
    if digits.is_empty() {
        return Ok(Vec::new());
    }
    Ok(hex::decode(digits)?)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn parse_http_body(raw: &[u8]) -> Result<Value> {
    let split = find_bytes(raw, b"\r\n\r\n").ok_or_else(|| {
        SdkError::InvalidResponse("http response has no header terminator".into())
    })?;
    let header_text = std::str::from_utf8(&raw[..split])
        .map_err(|_| SdkError::InvalidResponse("http headers are not utf8".into()))?;
    let mut content_length = None;
    let mut chunked = false;
    for line in header_text.lines().skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => {
                content_length = value.trim().parse::<usize>().ok();
            }
            "transfer-encoding" => {
                chunked = value.trim().eq_ignore_ascii_case("chunked");
            }
            _ => {}
        }
    }
    let rest = &raw[split + 4..];
    let body = if chunked {
        decode_chunked(rest)?
    } else if let Some(length) = content_length {
        if rest.len() < length {
            return Err(SdkError::InvalidResponse("http body truncated".into()));
        }
        rest[..length].to_vec()
    } else {
        rest.to_vec()
    };
    serde_json::from_slice(&body).map_err(SdkError::Json)
}

fn decode_chunked(input: &[u8]) -> Result<Vec<u8>> {
    let mut cursor = 0usize;
    let mut out = Vec::new();
    loop {
        let line_end = find_bytes(&input[cursor..], b"\r\n")
            .ok_or_else(|| SdkError::InvalidResponse("chunk size line missing".into()))?
            + cursor;
        let size_text = std::str::from_utf8(&input[cursor..line_end])
            .map_err(|_| SdkError::InvalidResponse("chunk size is not utf8".into()))?;
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("0").trim(), 16)
            .map_err(|_| SdkError::InvalidResponse("invalid chunk size".into()))?;
        cursor = line_end + 2;
        if size == 0 {
            return Ok(out);
        }
        if cursor + size + 2 > input.len() {
            return Err(SdkError::InvalidResponse("chunk body truncated".into()));
        }
        out.extend_from_slice(&input[cursor..cursor + size]);
        cursor += size + 2;
    }
}
