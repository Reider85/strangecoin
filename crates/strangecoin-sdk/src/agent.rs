//! AI-P05 agent identity and high-level client.
//!
//! `AgentWallet` reuses the S4-core-P02 HD layer: agent master
//! `m/44'/1234'/<agent_id>'`, sub-agents `/0/<sub_id>` and rotating session
//! keys `/1/<u31(SHA256(agent_id || "/session/" || session_id))>`. Key
//! material never leaves the keystore; the wallet is an agent-side object and
//! is never passed to an operator/node signing path (invariant #26).
//!
//! `AgentClient` is a thin convenience layer over the `agent_*` JSON-RPC
//! namespace. The node server is wired in AI-P06; a `-32601 MethodNotFound`
//! maps to a typed `NotAvailable` error instead of returning fabricated data
//! (honesty rule). S5-core-P06 / ADR-0032 turns the sponsor methods live and
//! maps `-32020/-32021/-32022` to typed paymaster errors.

use std::path::Path;

use secp256k1::SecretKey;
use serde_json::{json, Value};
use strangecoin_core::Transaction;
use strangecoin_wallet::{DerivationPath, HdKeystore, Mnemonic, Signer as WalletSigner};

use crate::agent_types::{AgentActivityItem, AgentInfo};
use crate::error::{Result, SdkError};
use crate::rpc::RpcClient;

/// Session ids are derived from a monotonic counter, never from a clock or
/// RNG (determinism checklist). The id is an input to the HD path hash.
pub const SESSION_ID_PREFIX: &str = "session-";

pub struct AgentWallet {
    keystore: HdKeystore,
    agent_id: String,
    chain_id: u32,
    root: String,
    session_seq: u64,
}

impl AgentWallet {
    pub fn new(
        mnemonic: &Mnemonic,
        passphrase: &str,
        password: &str,
        data_dir: &Path,
        agent_id: &str,
        chain_id: u32,
    ) -> Result<Self> {
        let root = DerivationPath::agent_root(agent_id)?;
        let keystore =
            HdKeystore::new(mnemonic, passphrase, password, data_dir, &root.to_string())?;
        Ok(Self {
            keystore,
            agent_id: agent_id.to_string(),
            chain_id,
            root: root.to_string(),
            session_seq: 0,
        })
    }

    pub fn load(
        password: &str,
        keystore_path: &Path,
        agent_id: &str,
        chain_id: u32,
    ) -> Result<Self> {
        let keystore = HdKeystore::load(password, keystore_path)?;
        let root = keystore.derivation_path().to_string();
        Ok(Self {
            keystore,
            agent_id: agent_id.to_string(),
            chain_id,
            root,
            session_seq: 0,
        })
    }

    pub fn info(&self) -> Result<AgentInfo> {
        Ok(AgentInfo {
            agent_id: self.agent_id.clone(),
            address: self.address()?,
            chain_id: self.chain_id,
        })
    }

    pub fn agent_id(&self) -> &str {
        &self.agent_id
    }

    pub fn root_path(&self) -> &str {
        &self.root
    }

    pub fn address(&self) -> Result<String> {
        Ok(self.keystore.address(self.chain_id)?)
    }

    pub fn subkey_address(&self, sub_id: u32) -> Result<String> {
        let path = DerivationPath::agent_subkey(&self.agent_id, sub_id)?;
        Ok(self
            .keystore
            .derive_address(&path.to_string(), self.chain_id)?)
    }

    /// Deterministically mint the next session id (counter only, no clock).
    pub fn rotate_session(&mut self) -> String {
        let id = format!("{SESSION_ID_PREFIX}{}", self.session_seq);
        self.session_seq = self.session_seq.saturating_add(1);
        id
    }

    pub fn session_path(&self, session_id: &str) -> Result<String> {
        Ok(DerivationPath::agent_session(&self.agent_id, session_id)?.to_string())
    }

    pub fn session_address(&self, session_id: &str) -> Result<String> {
        let path = self.session_path(session_id)?;
        Ok(self.keystore.derive_address(&path, self.chain_id)?)
    }

    pub fn sign(&self, tx: &mut Transaction) -> Result<()> {
        Ok(self.keystore.sign_transaction(tx, &self.root)?)
    }

    pub fn sign_with_session(&self, tx: &mut Transaction, session_id: &str) -> Result<()> {
        let path = self.session_path(session_id)?;
        Ok(self.keystore.sign_transaction(tx, &path)?)
    }

    /// Agent identity for ACP envelopes: the compressed public key of the
    /// master agent key (ADR-0028 Decision 1).
    pub fn secret(&self) -> Result<SecretKey> {
        Ok(self.keystore.derive_secret(&self.root)?)
    }

    pub fn session_secret(&self, session_id: &str) -> Result<SecretKey> {
        let path = self.session_path(session_id)?;
        Ok(self.keystore.derive_secret(&path)?)
    }

    pub fn keystore(&self) -> &HdKeystore {
        &self.keystore
    }
}

impl WalletSigner for AgentWallet {
    fn sign_transaction(
        &self,
        tx: &mut Transaction,
        _path: &str,
    ) -> std::result::Result<(), strangecoin_wallet::WalletError> {
        self.keystore.sign_transaction(tx, &self.root)
    }
}

/// High-level `agent_*` JSON-RPC client (AI-P04 surface, live since AI-P06).
///
/// The node exposes these methods through its opt-in `[rpc] agent_enabled`
/// listener (`AgentApiServer`). Methods the node lacks still surface as a
/// typed error; no method returns hardcoded activity or session data.
pub struct AgentClient {
    rpc: RpcClient,
}

impl AgentClient {
    pub fn new(rpc: RpcClient) -> Self {
        Self { rpc }
    }

    pub fn rpc(&self) -> &RpcClient {
        &self.rpc
    }

    async fn agent_call(&self, method: &str, params: Value) -> Result<Value> {
        match self.rpc.call(method, params).await {
            Ok(value) => Ok(value),
            Err(SdkError::Rpc { code: -32601, .. }) => Err(SdkError::NotAvailable(format!(
                "{method}: node does not expose agent_* JSON-RPC (AI-P06)"
            ))),
            Err(SdkError::Rpc {
                code: -32020,
                message,
            }) => Err(SdkError::SponsorQuotaExceeded(message)),
            Err(SdkError::Rpc {
                code: -32021,
                message,
            }) => Err(SdkError::PaymasterInsolvent(message)),
            Err(SdkError::Rpc {
                code: -32022,
                message,
            }) => Err(SdkError::SponsorPolicyDenied(message)),
            Err(err) => Err(err),
        }
    }

    pub async fn get_session(&self, agent_address: &str) -> Result<Value> {
        self.agent_call("agent_getSession", json!([agent_address]))
            .await
    }

    pub async fn acp_send(
        &self,
        token: &str,
        envelope: &strangecoin_net::AcpEnvelope,
    ) -> Result<Value> {
        crate::acp_client::AcpClient::relay_frame(&self.rpc, token, &envelope.encode_wire()).await
    }

    pub async fn sign_and_submit_batch(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_signAndSubmitBatch", json!([request]))
            .await
    }

    pub async fn estimate_task_cost(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_estimateTaskCost", json!([request]))
            .await
    }

    pub async fn get_activity(
        &self,
        session_id: &str,
        agent_address: &str,
    ) -> Result<Vec<AgentActivityItem>> {
        let value = self
            .agent_call(
                "agent_getActivity",
                json!([{ "session_id": session_id, "agent_address": agent_address }]),
            )
            .await?;
        // AI-P06: the server returns `{activities, total_count, has_more}`
        // (height-based pagination). Older array responses are still accepted
        // for compatibility with offline test servers.
        let items = value
            .get("activities")
            .and_then(serde_json::Value::as_array)
            .or_else(|| value.as_array())
            .ok_or_else(|| {
                SdkError::InvalidResponse("agent_getActivity did not return activities".into())
            })?;
        items
            .iter()
            .map(|item| {
                serde_json::from_value(item.clone())
                    .map_err(|err| SdkError::InvalidResponse(format!("bad activity item: {err}")))
            })
            .collect()
    }

    /// Live S5-core-P06 paymaster sponsorship (ADR-0032). The node returns
    /// `{user_op_hash, sponsorship_id, status}`; typed -32020/-32021/-32022
    /// failures are mapped by `agent_call`, while -32601 stays `NotAvailable`
    /// for a node without the live `agent_*` surface.
    pub async fn sponsor_tx(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_sponsorTx", json!([request])).await
    }

    pub async fn sponsor_transaction(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_sponsorTransaction", json!([request]))
            .await
    }

    pub async fn get_sponsorships(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_getSponsorships", json!([request]))
            .await
    }

    pub async fn revoke_sponsorship(&self, request: Value) -> Result<Value> {
        self.agent_call("agent_revokeSponsorship", json!([request]))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_wallet::{Language, Mnemonic};

    fn mnemonic() -> Mnemonic {
        Mnemonic::from_phrase(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            Language::English,
        )
        .unwrap()
    }

    #[test]
    fn agent_paths_and_session_rotation_are_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = AgentWallet::new(&mnemonic(), "", "pw", dir.path(), "agent-a", 3).unwrap();
        let b = AgentWallet::new(&mnemonic(), "", "pw", dir.path(), "agent-a", 3).unwrap();
        assert!(a.root_path().starts_with("m/44'/1234'/"));
        assert_eq!(a.root_path(), b.root_path());
        assert_eq!(a.address().unwrap(), b.address().unwrap());
        assert_eq!(a.subkey_address(7).unwrap(), b.subkey_address(7).unwrap());
        assert_eq!(a.rotate_session(), "session-0");
        assert_eq!(a.rotate_session(), "session-1");
        let s = "session-1";
        assert_eq!(a.session_address(s).unwrap(), b.session_address(s).unwrap());
        assert_ne!(a.session_address(s).unwrap(), a.address().unwrap());
        assert_eq!(a.session_secret(s).unwrap(), b.session_secret(s).unwrap());
    }
}
