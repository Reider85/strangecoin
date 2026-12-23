//! S4-core-P06: ledger seam. `RpcLedger` talks to a loopback node through the
//! production JSON-RPC surface; `MockLedger` keeps the HTTP tests hermetic
//! (no node, no network, no wall clock).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::error::FaucetError;
use super::http::post_json;

pub const RPC_PATH: &str = "/rpc";

pub struct RpcLedger {
    addr: SocketAddr,
}

impl RpcLedger {
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, FaucetError> {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        })
        .to_string();
        let (status, body) = post_json(self.addr, RPC_PATH, &payload).await?;
        if status != 200 {
            return Err(FaucetError::Rpc(format!("rpc http status {status}")));
        }
        let response: Value = serde_json::from_str(&body)?;
        if let Some(error) = response.get("error") {
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(-1);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown rpc error");
            return Err(FaucetError::Rpc(format!("rpc {code}: {message}")));
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }
}

fn quantity(value: &Value) -> Result<u64, FaucetError> {
    let text = value
        .as_str()
        .ok_or_else(|| FaucetError::Rpc("quantity result is not a string".into()))?;
    let digits = text
        .strip_prefix("0x")
        .ok_or_else(|| FaucetError::Rpc("quantity result has no 0x prefix".into()))?;
    u64::from_str_radix(digits, 16)
        .map_err(|err| FaucetError::Rpc(format!("bad quantity {text}: {err}")))
}

pub struct MockLedger {
    chain_id: u32,
    balances: Mutex<HashMap<String, u64>>,
    nonces: Mutex<HashMap<String, u64>>,
    submitted: Mutex<Vec<String>>,
    pub fail_submit: bool,
}

impl MockLedger {
    pub fn new(chain_id: u32) -> Self {
        Self {
            chain_id,
            balances: Mutex::new(HashMap::new()),
            nonces: Mutex::new(HashMap::new()),
            submitted: Mutex::new(Vec::new()),
            fail_submit: false,
        }
    }

    pub fn set_balance(&self, address: &str, balance: u64) {
        self.balances
            .lock()
            .expect("mock balance lock")
            .insert(address.to_string(), balance);
    }

    pub fn submitted(&self) -> Vec<String> {
        self.submitted.lock().expect("mock submit lock").clone()
    }
}

pub enum Ledger {
    Rpc(RpcLedger),
    Mock(MockLedger),
}

impl Ledger {
    pub fn rpc(addr: SocketAddr) -> Self {
        Self::Rpc(RpcLedger::new(addr))
    }

    pub fn mock(chain_id: u32) -> Self {
        Self::Mock(MockLedger::new(chain_id))
    }

    pub fn as_mock(&self) -> Option<&MockLedger> {
        match self {
            Self::Mock(mock) => Some(mock),
            Self::Rpc(_) => None,
        }
    }

    pub async fn chain_id(&self) -> Result<u32, FaucetError> {
        match self {
            Self::Rpc(rpc) => {
                let value = rpc.call("eth_chainId", json!([])).await?;
                let id = quantity(&value)?;
                u32::try_from(id).map_err(|_| FaucetError::Rpc("chain_id does not fit u32".into()))
            }
            Self::Mock(mock) => Ok(mock.chain_id),
        }
    }

    pub async fn balance(&self, address: &str) -> Result<u64, FaucetError> {
        match self {
            Self::Rpc(rpc) => {
                let value = rpc
                    .call("eth_getBalance", json!([address, "latest"]))
                    .await?;
                quantity(&value)
            }
            Self::Mock(mock) => Ok(mock
                .balances
                .lock()
                .expect("mock balance lock")
                .get(address)
                .copied()
                .unwrap_or(0)),
        }
    }

    pub async fn nonce(&self, address: &str) -> Result<u64, FaucetError> {
        match self {
            Self::Rpc(rpc) => {
                let value = rpc
                    .call("eth_getTransactionCount", json!([address, "latest"]))
                    .await?;
                quantity(&value)
            }
            Self::Mock(mock) => Ok(mock
                .nonces
                .lock()
                .expect("mock nonce lock")
                .get(address)
                .copied()
                .unwrap_or(0)),
        }
    }

    /// S5-ui-P01: live `eth_gasPrice` quote (None for the mock ledger — honest
    /// "fee market data unavailable", never a fabricated value).
    pub async fn gas_price(&self) -> Result<Option<u64>, FaucetError> {
        match self {
            Self::Rpc(rpc) => {
                let value = rpc.call("eth_gasPrice", json!([])).await?;
                Ok(Some(quantity(&value)?))
            }
            Self::Mock(_) => Ok(None),
        }
    }

    pub async fn submit(&self, raw_hex: &str) -> Result<String, FaucetError> {
        match self {
            Self::Rpc(rpc) => {
                let value = rpc.call("eth_sendRawTransaction", json!([raw_hex])).await?;
                value
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(|| FaucetError::Rpc("submit result is not a txid string".into()))
            }
            Self::Mock(mock) => {
                if mock.fail_submit {
                    return Err(FaucetError::Rpc("mock submit failure".into()));
                }
                let txid = blake3::hash(raw_hex.as_bytes()).to_hex().to_string();
                mock.submitted
                    .lock()
                    .expect("mock submit lock")
                    .push(raw_hex.to_string());
                Ok(format!("0x{txid}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_ledger_returns_deterministic_txids() {
        let ledger = Ledger::mock(3);
        let first = ledger.submit("0x00").await.unwrap();
        let second = ledger.submit("0x00").await.unwrap();
        assert_eq!(first, second);
        assert_eq!(ledger.as_mock().unwrap().submitted().len(), 2);
        assert_eq!(ledger.chain_id().await.unwrap(), 3);
    }

    #[test]
    fn quantity_parsing_is_strict() {
        assert_eq!(quantity(&json!("0x2a")).unwrap(), 42);
        assert!(quantity(&json!("2a")).is_err());
        assert!(quantity(&json!(42)).is_err());
        assert!(quantity(&json!("0xzz")).is_err());
    }
}
