//! Live `agent_*` JSON-RPC methods (AI-P04 registry, AI-P06 wiring).
//!
//! Every value returned here comes from an injected data source — the node's
//! [`ApiContext`](crate::context::ApiContext), an `ActivityIndex`, or an
//! authenticated session. There are no fixture branches: an unwired context
//! fails closed with a typed error instead of fabricating chain data.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
use secp256k1::{Message, PublicKey, Secp256k1};
use strangecoin_core::batch::{derive_batch_txid, encode_execute, BatchEntry, MAX_BATCH_ENTRIES};
use strangecoin_core::serialize::serialize_transaction;
use strangecoin_core::types::{AgentId, CallTx, Transaction};

use crate::acp_relay::{relay_error, MAX_ACP_RELAY_BYTES};
use crate::activity::ActivityIndex;
use crate::backend::{BackendError, TxConfirmation};
use crate::context::{derive_session_subkey, subkey_address, ApiContext, BatchRecord};
use crate::error::{AgentError, AgentResult};
use crate::session::{AgentSession, AgentSessionManager, SessionMetadata, SessionPermission};

/// Method registry for the `agent_*` namespace.
pub struct MethodRegistry {
    methods: HashMap<String, Box<dyn AgentMethod + Send + Sync>>,
}

/// The 15 live methods: the AI-P04 twelve, two spec-named ones and the
/// AI-P09 ACP relay.
#[derive(Debug, Clone, Copy)]
enum MethodKind {
    GetSession,
    GetSessionInfo,
    CloseSession,
    SignAndSubmitBatch,
    GetBatchStatus,
    GetBatchReceipts,
    GetActivity,
    GetBalance,
    GetNonce,
    EstimateTaskCost,
    SponsorTx,
    SponsorTransaction,
    GetSponsorships,
    RevokeSponsorship,
    AcpSend,
}

struct AgentMethodImpl {
    kind: MethodKind,
    session_manager: Arc<AgentSessionManager>,
    index: Arc<dyn ActivityIndex>,
    runtime: Option<Arc<ApiContext>>,
}

impl AgentMethodImpl {
    fn new(
        kind: MethodKind,
        session_manager: Arc<AgentSessionManager>,
        index: Arc<dyn ActivityIndex>,
        runtime: Option<Arc<ApiContext>>,
    ) -> Self {
        AgentMethodImpl {
            kind,
            session_manager,
            index,
            runtime,
        }
    }

    fn runtime(&self) -> AgentResult<&Arc<ApiContext>> {
        self.runtime.as_ref().ok_or_else(|| {
            AgentError::InternalError(
                "agent_* live surface is not wired (enable [rpc] agent_enabled)".into(),
            )
        })
    }

    fn stale(&self) -> AgentResult<Value> {
        Err(AgentError::NotImplemented(
            "agent_sponsorTx not implemented until Stage 5 paymaster (ADR-0032)".into(),
        ))
    }
}

impl MethodRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        MethodRegistry {
            methods: HashMap::new(),
        }
    }

    /// Register all agent methods with no indexer source. `agent_getActivity`
    /// then fails closed with a typed error; methods needing a live backend
    /// also fail closed (no fixture data).
    pub async fn register_all_methods(
        &mut self,
        session_manager: &Arc<AgentSessionManager>,
        auth: &Arc<crate::auth::AuthMiddleware>,
    ) -> AgentResult<()> {
        self.register_all_methods_with_activity(
            session_manager,
            auth,
            Arc::new(crate::activity::UnavailableIndex),
        )
        .await
    }

    /// Register all methods against an explicit activity source.
    pub async fn register_all_methods_with_activity(
        &mut self,
        session_manager: &Arc<AgentSessionManager>,
        _auth: &Arc<crate::auth::AuthMiddleware>,
        activity: Arc<dyn ActivityIndex>,
    ) -> AgentResult<()> {
        use MethodKind::*;
        for kind in [
            GetSession,
            GetSessionInfo,
            CloseSession,
            SignAndSubmitBatch,
            GetBatchStatus,
            GetBatchReceipts,
            GetActivity,
            GetBalance,
            GetNonce,
            EstimateTaskCost,
            SponsorTx,
            SponsorTransaction,
            GetSponsorships,
            RevokeSponsorship,
            AcpSend,
        ] {
            self.register_method(
                kind.name(),
                Box::new(AgentMethodImpl::new(
                    kind,
                    session_manager.clone(),
                    activity.clone(),
                    None,
                )),
            );
        }
        Ok(())
    }

    /// Register the live node surface (AI-P06). All sources are injected via
    /// `ApiContext`; no method can fall back to data authored in this crate.
    pub fn register_all_live(&mut self, context: &Arc<ApiContext>) {
        use MethodKind::*;
        for kind in [
            GetSession,
            GetSessionInfo,
            CloseSession,
            SignAndSubmitBatch,
            GetBatchStatus,
            GetBatchReceipts,
            GetActivity,
            GetBalance,
            GetNonce,
            EstimateTaskCost,
            SponsorTx,
            SponsorTransaction,
            GetSponsorships,
            RevokeSponsorship,
            AcpSend,
        ] {
            self.register_method(
                kind.name(),
                Box::new(AgentMethodImpl::new(
                    kind,
                    context.session_manager.clone(),
                    context.activity.clone(),
                    Some(context.clone()),
                )),
            );
        }
    }

    /// Register a single method.
    pub fn register_method(&mut self, name: &str, method: Box<dyn AgentMethod + Send + Sync>) {
        self.methods.insert(name.to_string(), method);
    }

    pub fn is_empty(&self) -> bool {
        self.methods.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.methods.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.methods.len()
    }

    /// Execute a method against an already-authenticated session.
    pub async fn execute_method(
        &self,
        method_name: &str,
        session: &AgentSession,
        params: Option<Value>,
    ) -> AgentResult<Value> {
        let method = self
            .methods
            .get(method_name)
            .ok_or_else(|| AgentError::MethodNotFound(method_name.to_string()))?;
        if !self.check_method_permissions(method_name, &session.permissions) {
            return Err(AgentError::permission_denied(method_name));
        }
        method.execute(session, params).await
    }

    /// The AI-P04 permission matrix, extended with the two spec-named methods.
    pub fn check_method_permissions(
        &self,
        method_name: &str,
        permissions: &[SessionPermission],
    ) -> bool {
        let needed = match method_name {
            "agent_getSession" => return true,
            "agent_getSessionInfo"
            | "agent_getBatchStatus"
            | "agent_getBatchReceipts"
            | "agent_getBalance"
            | "agent_getNonce"
            | "agent_estimateTaskCost" => SessionPermission::ReadAccount,
            "agent_closeSession" => SessionPermission::ManageSessions,
            "agent_signAndSubmitBatch" | "agent_acpSend" => {
                return permissions.iter().any(|p| {
                    p.includes(&SessionPermission::SubmitTransaction)
                        || p.includes(&SessionPermission::ManageBatches)
                })
            }
            "agent_getActivity" => SessionPermission::ReadActivity,
            "agent_sponsorTx"
            | "agent_sponsorTransaction"
            | "agent_getSponsorships"
            | "agent_revokeSponsorship" => SessionPermission::SponsorTransactions,
            _ => return true,
        };
        permissions.iter().any(|p| p.includes(&needed))
    }
}

impl Default for MethodRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl MethodKind {
    fn name(self) -> &'static str {
        match self {
            MethodKind::GetSession => "agent_getSession",
            MethodKind::GetSessionInfo => "agent_getSessionInfo",
            MethodKind::CloseSession => "agent_closeSession",
            MethodKind::SignAndSubmitBatch => "agent_signAndSubmitBatch",
            MethodKind::GetBatchStatus => "agent_getBatchStatus",
            MethodKind::GetBatchReceipts => "agent_getBatchReceipts",
            MethodKind::GetActivity => "agent_getActivity",
            MethodKind::GetBalance => "agent_getBalance",
            MethodKind::GetNonce => "agent_getNonce",
            MethodKind::EstimateTaskCost => "agent_estimateTaskCost",
            MethodKind::SponsorTx => "agent_sponsorTx",
            MethodKind::SponsorTransaction => "agent_sponsorTransaction",
            MethodKind::GetSponsorships => "agent_getSponsorships",
            MethodKind::RevokeSponsorship => "agent_revokeSponsorship",
            MethodKind::AcpSend => "agent_acpSend",
        }
    }
}

/// Agent method trait (session is already authenticated by the transport).
#[async_trait::async_trait]
pub trait AgentMethod: Send + Sync {
    async fn execute(&self, session: &AgentSession, params: Option<Value>) -> AgentResult<Value>;
}

/// SDK/RPC clients send either `{...}` or `[{...}]`; accept both.
fn object_params(params: Option<Value>) -> Value {
    match params {
        Some(Value::Array(mut values)) if values.len() == 1 => values.remove(0),
        Some(value) => value,
        None => Value::Null,
    }
}

fn agent_pubkey(bytes: &str) -> AgentResult<[u8; 33]> {
    let raw = hex::decode(bytes)
        .map_err(|_| AgentError::InvalidParameters("bad agent_pubkey hex".into()))?;
    <[u8; 33]>::try_from(raw.as_slice())
        .map_err(|_| AgentError::InvalidParameters("agent_pubkey must be 33 bytes".into()))
}

#[async_trait::async_trait]
impl AgentMethod for AgentMethodImpl {
    async fn execute(&self, session: &AgentSession, params: Option<Value>) -> AgentResult<Value> {
        match self.kind {
            MethodKind::GetSession => self.get_session(session, params).await,
            MethodKind::GetSessionInfo => self.get_session_info(session).await,
            MethodKind::CloseSession => {
                self.session_manager
                    .close_session(&session.session_id)
                    .await?;
                Ok(serde_json::json!({
                    "success": true,
                    "session_id": session.session_id,
                    "message": "Session closed successfully"
                }))
            }
            MethodKind::SignAndSubmitBatch => self.sign_and_submit_batch(session, params).await,
            MethodKind::GetBatchStatus => self.get_batch_status(params).await,
            MethodKind::GetBatchReceipts => self.get_batch_receipts(params).await,
            MethodKind::GetActivity => self.get_activity(params).await,
            MethodKind::GetBalance => self.get_balance(session, params).await,
            MethodKind::GetNonce => self.get_nonce(session, params).await,
            MethodKind::EstimateTaskCost => self.estimate_task_cost(session, params).await,
            MethodKind::AcpSend => self.acp_send(params).await,
            MethodKind::SponsorTx
            | MethodKind::SponsorTransaction
            | MethodKind::GetSponsorships
            | MethodKind::RevokeSponsorship => self.stale(),
        }
    }
}

impl AgentMethodImpl {
    async fn acp_send(&self, params: Option<Value>) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let params = object_params(params);
        let frame = params
            .get("frame")
            .and_then(Value::as_str)
            .ok_or_else(|| AgentError::invalid_parameters("agent_acpSend needs frame (hex)"))?;
        let bytes = hex::decode(frame)
            .map_err(|_| AgentError::invalid_parameters("agent_acpSend frame is not hex"))?;
        if bytes.len() > MAX_ACP_RELAY_BYTES {
            return Err(AgentError::invalid_parameters(&format!(
                "ACP frame exceeds {MAX_ACP_RELAY_BYTES} bytes: {}",
                bytes.len()
            )));
        }
        let outcome = ctx.acp_relay.relay(&bytes).map_err(relay_error)?;
        Ok(serde_json::json!({
            "status": "accepted",
            "kind": outcome.kind,
            "sender_agent_id": outcome.sender_agent_id,
            "escrow_txid": outcome.escrow_txid,
        }))
    }

    /// Two-step session open: challenge issue, then signature verification.
    /// Without a live context the method echoes the authenticated session
    /// (AI-P04 compatibility); that echo is not chain data.
    async fn get_session(
        &self,
        session: &AgentSession,
        params: Option<Value>,
    ) -> AgentResult<Value> {
        let Some(ctx) = &self.runtime else {
            return Ok(serde_json::json!({
                "session_id": session.session_id,
                "agent_id": hex::encode(session.agent_id.0),
                "created_at": session.created_at,
                "expires_at": session.expires_at,
                "permissions": session.permissions,
                "metadata": session.metadata
            }));
        };

        let req: GetSessionRequest = serde_json::from_value(object_params(params))
            .map_err(|err| AgentError::InvalidParameters(err.to_string()))?;
        let pubkey = agent_pubkey(&req.agent_pubkey)?;

        let Some(signature) = req.challenge_signature else {
            let (id, challenge) = ctx.challenges.issue_at(pubkey).await?;
            return Ok(serde_json::json!({
                "challenge_id": id,
                "challenge": hex::encode(challenge),
                "status": "challenge_issued"
            }));
        };

        let id = req.challenge_id.ok_or_else(|| {
            AgentError::invalid_parameters("challenge_id is required with a signature")
        })?;
        let challenge = ctx.challenges.consume_at(&id, pubkey).await?;
        let signature = hex::decode(signature).map_err(|_| AgentError::InvalidSignature)?;
        if signature.len() != 65 {
            return Err(AgentError::InvalidSignature);
        }
        let secp = Secp256k1::new();
        let recovery =
            RecoveryId::from_i32(signature[64] as i32).map_err(|_| AgentError::InvalidSignature)?;
        let recoverable = RecoverableSignature::from_compact(&signature[..64], recovery)
            .map_err(|_| AgentError::InvalidSignature)?;
        let message = Message::from_digest(challenge);
        let recovered = secp
            .recover_ecdsa(&message, &recoverable)
            .map_err(|_| AgentError::InvalidSignature)?;
        if recovered.serialize() != pubkey {
            return Err(AgentError::InvalidSignature);
        }

        let height = (ctx.height_now)();
        let mut hasher = blake3::Hasher::new();
        hasher.update(&pubkey);
        hasher.update(&challenge);
        hasher.update(&height.to_be_bytes());
        let session_id = format!("agent_{}", hasher.finalize().to_hex());
        let created = ctx
            .session_manager
            .create_session_with_id(
                session_id,
                AgentId(pubkey),
                vec![
                    SessionPermission::ReadAccount,
                    SessionPermission::SubmitTransaction,
                    SessionPermission::ManageBatches,
                    SessionPermission::ReadActivity,
                    SessionPermission::ManageSessions,
                    SessionPermission::SponsorTransactions,
                ],
                SessionMetadata {
                    max_batch_size: MAX_BATCH_ENTRIES,
                    ..SessionMetadata::default()
                },
            )
            .await?;
        let subkey =
            derive_session_subkey(&ctx.config.effective_subkey_seed(), &created.session_id);
        ctx.subkeys
            .write()
            .await
            .insert(created.session_id.clone(), subkey);
        Ok(serde_json::json!({
            "session_id": created.session_id,
            "agent_id": hex::encode(created.agent_id.0),
            "expires_at_height": created.expires_at_height,
            "status": "opened"
        }))
    }

    async fn get_session_info(&self, session: &AgentSession) -> AgentResult<Value> {
        let common = serde_json::json!({
            "session_id": session.session_id,
            "agent_id": hex::encode(session.agent_id.0),
            "created_at_height": session.created_at_height,
            "expires_at_height": session.expires_at_height,
            "permissions": session.permissions,
            "metadata": session.metadata
        });
        if let Some(ctx) = &self.runtime {
            let height = (ctx.height_now)();
            let mut out = common;
            let obj = out.as_object_mut().expect("json object");
            obj.insert(
                "blocks_to_expiry".into(),
                serde_json::json!(session
                    .expires_at_height
                    .map_or(0, |h| h.saturating_sub(height))),
            );
            return Ok(out);
        }
        let mut out = common;
        let now = chrono::Utc::now();
        let obj = out.as_object_mut().expect("json object");
        obj.insert(
            "created_at".into(),
            serde_json::to_value(session.created_at).unwrap_or(Value::Null),
        );
        obj.insert(
            "expires_at".into(),
            serde_json::to_value(session.expires_at).unwrap_or(Value::Null),
        );
        obj.insert(
            "last_activity".into(),
            serde_json::to_value(session.last_activity).unwrap_or(Value::Null),
        );
        obj.insert(
            "time_to_expiry".into(),
            serde_json::json!(session.expires_at.signed_duration_since(now).num_seconds()),
        );
        Ok(out)
    }

    /// Sign one outer `BatchExecutor.execute` tx with the session subkey and
    /// submit it. Keyless nodes fail before building or submitting anything.
    async fn sign_and_submit_batch(
        &self,
        session: &AgentSession,
        params: Option<Value>,
    ) -> AgentResult<Value> {
        let req: BatchRequest = serde_json::from_value(object_params(params))
            .map_err(|err| AgentError::InvalidParameters(err.to_string()))?;
        let ctx = self.runtime()?;
        if req.transactions.len() > session.metadata.max_batch_size {
            return Err(AgentError::invalid_parameters(&format!(
                "Batch size exceeds maximum allowed: {}",
                session.metadata.max_batch_size
            )));
        }
        if req.transactions.len() > MAX_BATCH_ENTRIES || req.transactions.is_empty() {
            return Err(AgentError::invalid_parameters(
                "batch entry count must be 1..=64",
            ));
        }
        if ctx.signer_mode == crate::context::SignerMode::None {
            return Err(AgentError::SigningUnavailable(
                "node has no agent signing key; set [rpc] agent_signer = \"node_seed\"".into(),
            ));
        }
        if ctx.config.batch_executor.trim().is_empty() {
            return Err(AgentError::invalid_parameters(
                "no BatchExecutor configured ([rpc] agent_batch_executor)",
            ));
        }
        let entries: Vec<BatchEntry> = req
            .transactions
            .iter()
            .map(|tx| match tx {
                Transaction::Transfer(t) => Ok(BatchEntry {
                    to: t.to.clone(),
                    value: t.amount,
                    data: Vec::new(),
                }),
                Transaction::Call(t) => Ok(BatchEntry {
                    to: t.to.clone(),
                    value: t.value,
                    data: t.data.clone(),
                }),
                Transaction::Create(_) => Err(AgentError::invalid_parameters(
                    "Create transactions are not batchable",
                )),
                Transaction::Sealed(_) | Transaction::Reveal(_) => {
                    Err(AgentError::invalid_parameters(
                        "sealed/reveal transactions are not batchable",
                    ))
                }
            })
            .collect::<AgentResult<Vec<_>>>()?;
        let calldata = encode_execute(&entries)
            .map_err(|err| AgentError::BatchProcessing(format!("encode: {err}")))?;
        let subkey = ctx
            .subkeys
            .read()
            .await
            .get(&session.session_id)
            .cloned()
            .ok_or_else(|| AgentError::SigningUnavailable("no session subkey".into()))?;
        let chain_id = ctx.backend.chain_id();
        let from = subkey_address(&subkey, chain_id)?;
        let value = entries.iter().map(|entry| entry.value).sum();
        let mut tx = Transaction::Call(CallTx {
            from,
            to: ctx.config.batch_executor.clone(),
            data: calldata,
            value,
            gas_limit: ctx.config.batch_gas_limit,
            max_fee_per_gas: 0,
            max_priority_fee_per_gas: 0,
            nonce: ctx.backend.next_nonce(&subkey_address(&subkey, chain_id)?),
            chain_id,
            signature: Vec::new(),
        });
        let digest = blake3::hash(&serialize_transaction(&tx));
        let message = Message::from_digest(*digest.as_bytes());
        let secp = Secp256k1::new();
        let signature = secp.sign_ecdsa_recoverable(&message, &subkey);
        let (recovery, compact) = signature.serialize_compact();
        tx.signature_mut().extend_from_slice(&compact);
        tx.signature_mut().push(recovery.to_i32() as u8);
        let outer = ctx.backend.submit_tx(tx)?;
        let outer_txid = hex::encode(outer);
        let txids: Vec<String> = (0..entries.len())
            .map(|index| hex::encode(derive_batch_txid(&outer, index as u32)))
            .collect();
        let batch_id = req
            .batch_id
            .unwrap_or_else(|| hex::encode(blake3::hash(outer.as_slice()).as_bytes()));
        let record = BatchRecord {
            batch_id: batch_id.clone(),
            session_id: session.session_id.clone(),
            agent_id: session.agent_id.clone(),
            created_height: ctx.backend.tip_height(),
            outer_txid: outer_txid.clone(),
            txids: txids.clone(),
            entry_count: entries.len(),
        };
        ctx.batch_store.put(&record).await?;
        let transactions = txids
            .iter()
            .enumerate()
            .map(|(index, txid)| {
                serde_json::json!({
                    "index": index,
                    "txid": txid,
                    "status": "queued",
                    "error": null
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "batch_id": batch_id,
            "outer_txid": outer_txid,
            "transactions": transactions,
            "total_count": txids.len(),
            "status": "queued",
            "created_height": record.created_height
        }))
    }

    async fn get_batch_status(&self, params: Option<Value>) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let req: BatchStatusRequest = serde_json::from_value(object_params(params))
            .map_err(|_| AgentError::invalid_parameters("Invalid batch status request"))?;
        let record = ctx.batch_store.get(&req.batch_id).await?.ok_or_else(|| {
            AgentError::BatchProcessing(format!("unknown batch {}", req.batch_id))
        })?;
        let confirmation = ctx.backend.tx_confirmation(&record.outer_txid)?;
        let (status, height) = match confirmation {
            TxConfirmation::Mempool => ("queued", None),
            TxConfirmation::Confirmed { height } => ("confirmed", Some(height)),
        };
        Ok(serde_json::json!({
            "batch_id": record.batch_id,
            "outer_txid": record.outer_txid,
            "status": status,
            "height": height,
            "processed_count": record.entry_count,
            "total_count": record.entry_count,
            "failed_count": 0,
            "created_height": record.created_height
        }))
    }

    async fn get_batch_receipts(&self, params: Option<Value>) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let req: BatchReceiptsRequest = serde_json::from_value(object_params(params))
            .map_err(|_| AgentError::invalid_parameters("Invalid batch receipts request"))?;
        let record = ctx.batch_store.get(&req.batch_id).await?.ok_or_else(|| {
            AgentError::BatchProcessing(format!("unknown batch {}", req.batch_id))
        })?;
        // No receipts CF exists (S3-P11 tip-only limitation): report the
        // confirmation state, never invent gas or logs.
        let status = match ctx.backend.tx_confirmation(&record.outer_txid)? {
            TxConfirmation::Mempool => "pending",
            TxConfirmation::Confirmed { .. } => "confirmed",
        };
        let receipts = record
            .txids
            .iter()
            .map(|txid| serde_json::json!({ "txid": txid, "status": status, "gas_used": null, "logs": [] }))
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "batch_id": record.batch_id,
            "receipts": receipts,
            "receipts_available": false,
            "note": "node stores no receipts column family; only confirmation state is available"
        }))
    }

    async fn get_activity(&self, params: Option<Value>) -> AgentResult<Value> {
        let req: ActivityRequest = serde_json::from_value(object_params(params))
            .map_err(|err| AgentError::InvalidParameters(err.to_string()))?;
        let limit = req.limit.unwrap_or(50).clamp(1, 100);
        let query = crate::activity::ActivityQuery {
            agent_id: req.agent_id,
            counterparty: req.counterparty,
            kind: req.kind,
            from_height: req.from_height,
            to_height: req.to_height,
            // BF-S4-P07: one extra row is the honest pagination probe.
            limit: limit + 1,
        };
        let index: &(dyn ActivityIndex + Send + Sync) = match &self.runtime {
            Some(ctx) => ctx.activity.as_ref(),
            None => self.index.as_ref(),
        };
        let rows = index
            .activities(&query)
            .map_err(AgentError::IndexerUnavailable)?;
        let has_more = rows.len() > limit;
        let activities = rows
            .into_iter()
            .take(limit)
            .map(|row| serde_json::to_value(row).unwrap_or(Value::Null))
            .collect::<Vec<_>>();
        let total_count = index
            .count(&query)
            .map_err(AgentError::IndexerUnavailable)?;
        Ok(serde_json::json!({
            "activities": activities,
            "total_count": total_count,
            "has_more": has_more
        }))
    }

    async fn get_balance(
        &self,
        session: &AgentSession,
        params: Option<Value>,
    ) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let req: BalanceRequest = serde_json::from_value(object_params(params)).unwrap_or_default();
        let chain_id = ctx.backend.chain_id();
        let address = match req.address {
            Some(address) => address,
            None => {
                let pubkey = PublicKey::from_slice(&session.agent_id.0).map_err(|_| {
                    AgentError::InvalidParameters("agent_id is not a public key".into())
                })?;
                strangecoin_core::address::encode_address(&pubkey, chain_id)
                    .map_err(|err| AgentError::InvalidParameters(format!("address: {err}")))?
            }
        };
        // BF-S4-P07: never report a literal "0" as a mempool balance. The
        // fallback capability marker is explicit; other backend failures are
        // propagated instead of being hidden behind a plausible value.
        let (pending, pending_available, pending_note) = match ctx.backend.pending_balance(&address)
        {
            Ok(value) => (Value::String(value.to_string()), true, Value::Null),
            Err(BackendError::Unsupported(_)) => (
                Value::Null,
                false,
                Value::String("unsupported_until_stage_5".into()),
            ),
            Err(err) => return Err(err.into()),
        };
        Ok(serde_json::json!({
            "address": address,
            "balance": ctx.backend.get_balance(&address).to_string(),
            "pending": pending,
            "pending_available": pending_available,
            "pending_note": pending_note,
            "currency": "STR"
        }))
    }

    async fn get_nonce(&self, session: &AgentSession, params: Option<Value>) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let req: NonceRequest = serde_json::from_value(object_params(params)).unwrap_or_default();
        let chain_id = ctx.backend.chain_id();
        let address = match req.address {
            Some(address) => address,
            None => {
                let pubkey = PublicKey::from_slice(&session.agent_id.0).map_err(|_| {
                    AgentError::InvalidParameters("agent_id is not a public key".into())
                })?;
                strangecoin_core::address::encode_address(&pubkey, chain_id)
                    .map_err(|err| AgentError::InvalidParameters(format!("address: {err}")))?
            }
        };
        Ok(serde_json::json!({
            "address": address,
            "nonce": ctx.backend.get_nonce(&address),
            "next_nonce": ctx.backend.next_nonce(&address)
        }))
    }

    /// Real read-only VM dry-run plus the fixed-fee escrow formula. Stage 5
    /// replaces both constants; no price is invented here.
    async fn estimate_task_cost(
        &self,
        session: &AgentSession,
        params: Option<Value>,
    ) -> AgentResult<Value> {
        let ctx = self.runtime()?;
        let req: TaskCostRequest = serde_json::from_value(object_params(params))
            .map_err(|err| AgentError::InvalidParameters(err.to_string()))?;
        let spec = req.task_spec;
        let kind = spec
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| AgentError::invalid_parameters("task_spec.type is required"))?;
        let from = match req.from {
            Some(from) => from,
            None => {
                let pubkey = PublicKey::from_slice(&session.agent_id.0).map_err(|_| {
                    AgentError::InvalidParameters("agent_id is not a public key".into())
                })?;
                strangecoin_core::address::encode_address(&pubkey, ctx.backend.chain_id())
                    .map_err(|err| AgentError::InvalidParameters(format!("address: {err}")))?
            }
        };
        let gas_limit = ctx.config.batch_gas_limit.max(1);
        let gas_units = match kind {
            "transfer" => 0u64,
            "call" => {
                let to = spec
                    .get("to")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AgentError::invalid_parameters("call task needs `to`"))?;
                let data = spec
                    .get("data")
                    .and_then(Value::as_str)
                    .map(hex::decode)
                    .transpose()
                    .map_err(|_| AgentError::invalid_parameters("invalid hex `data`"))?
                    .unwrap_or_default();
                let value = spec.get("value").and_then(Value::as_u64).unwrap_or(0);
                let outcome = ctx
                    .backend
                    .simulate_call(&from, to, data, value, gas_limit)?;
                if !outcome.success {
                    return Err(AgentError::TransactionValidation(
                        "simulated task frame reverted".into(),
                    ));
                }
                outcome.gas_used
            }
            "acp_task" => {
                if ctx.config.escrow_vault.trim().is_empty() {
                    return Err(AgentError::invalid_parameters(
                        "acp_task cost needs a deployed EscrowVault (set [rpc] agent_escrow_vault)",
                    ));
                }
                ctx.backend
                    .simulate_call(&from, &ctx.config.escrow_vault, Vec::new(), 0, gas_limit)?
                    .gas_used
            }
            other => {
                return Err(AgentError::invalid_parameters(&format!(
                    "unsupported task type: {other}"
                )))
            }
        };
        // S5-core-P03 / ADR-0039 honesty closeout: the quote is a real EIP-1559
        // price from the committed tip, never a hardcoded constant. Before
        // SCIP-3 activates the fee is honestly zero.
        let quote = ctx.backend.current_fee();
        let base_fee = quote
            .filter(|q| q.active)
            .map(|q| q.base_fee_per_gas)
            .unwrap_or(0);
        let tip = quote
            .filter(|q| q.active)
            .map(|q| q.suggested_tip_per_gas)
            .unwrap_or(0);
        let unit_price = base_fee.saturating_add(tip);
        let fee_sc = gas_units.saturating_mul(unit_price);
        let escrow_gas = if ctx.config.escrow_vault.trim().is_empty() {
            0
        } else {
            ctx.backend
                .simulate_call(&from, &ctx.config.escrow_vault, Vec::new(), 0, gas_limit)?
                .gas_used
                .saturating_mul(2)
        };
        let escrow_sc = escrow_gas.saturating_mul(unit_price);
        let amount = spec.get("amount").and_then(Value::as_u64).unwrap_or(0);
        Ok(serde_json::json!({
            "gas_units": gas_units,
            "fee_sc": fee_sc.to_string(),
            "acp_escrow_cost_sc": escrow_sc.to_string(),
            "total_sc": amount.saturating_add(fee_sc).saturating_add(escrow_sc).to_string(),
            "base_fee_per_gas": base_fee,
            "suggested_tip_per_gas": tip,
            "fee_market_active": unit_price > 0,
            "escrow_available": !ctx.config.escrow_vault.trim().is_empty()
        }))
    }
}

/// Session-open request (two steps, one method name).
#[derive(Debug, Deserialize)]
struct GetSessionRequest {
    agent_pubkey: String,
    #[serde(default)]
    challenge_id: Option<String>,
    #[serde(default)]
    challenge_signature: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BatchRequest {
    transactions: Vec<Transaction>,
    #[serde(default)]
    batch_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BatchStatusRequest {
    batch_id: String,
}

#[derive(Debug, Deserialize)]
struct BatchReceiptsRequest {
    batch_id: String,
}

#[derive(Debug, Deserialize, Default)]
struct ActivityRequest {
    limit: Option<usize>,
    #[allow(dead_code)]
    offset: Option<usize>,
    #[allow(dead_code)]
    start_time: Option<String>,
    #[allow(dead_code)]
    end_time: Option<String>,
    agent_id: Option<String>,
    counterparty: Option<String>,
    /// S4-ui-P02: exact activity-kind filter (`acp_task`, `batch`, …).
    kind: Option<String>,
    from_height: Option<u64>,
    to_height: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
struct BalanceRequest {
    address: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct NonceRequest {
    address: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TaskCostRequest {
    task_spec: Value,
    #[serde(default)]
    from: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn test_method_registry() {
        let mut registry = MethodRegistry::new();
        let session_manager = Arc::new(AgentSessionManager::new(
            Arc::new(crate::session::InMemorySessionStore::new()),
            crate::auth::AgentAuth::new(),
            Duration::from_secs(3600),
            10,
        ));
        let auth = Arc::new(crate::auth::AuthMiddleware::new());

        registry
            .register_all_methods(&session_manager, &auth)
            .await
            .unwrap();

        assert!(registry.contains("agent_getSession"));
        assert!(registry.contains("agent_getBalance"));
        assert!(registry.contains("agent_sponsorTransaction"));
        assert!(registry.contains("agent_estimateTaskCost"));
        assert!(registry.contains("agent_sponsorTx"));
        assert_eq!(registry.len(), 15);
    }

    #[tokio::test]
    async fn test_batch_request_parsing() {
        let batch_json = serde_json::json!({
            "transactions": [
                {
                    "type": "transfer",
                    "sender": "0x1234567890abcdef",
                    "receiver": "0xabcdef1234567890",
                    "amount": 1000000,
                    "nonce": 1,
                    "fee": 100,
                    "chain_id": 3,
                    "signature": vec![18u8; 65]
                }
            ]
        });
        let normalized = object_params(Some(batch_json));
        let batch: BatchRequest = serde_json::from_value(normalized).unwrap();
        assert_eq!(batch.transactions.len(), 1);
    }

    #[tokio::test]
    async fn test_permission_checking() {
        let registry = MethodRegistry::new();
        let permissions = vec![SessionPermission::FullAccess];
        assert!(registry.check_method_permissions("agent_getSession", &permissions));
        assert!(registry.check_method_permissions("agent_signAndSubmitBatch", &permissions));
        assert!(registry.check_method_permissions("agent_sponsorTransaction", &permissions));
        assert!(registry.check_method_permissions("agent_estimateTaskCost", &permissions));
        assert!(!MethodRegistry::new()
            .check_method_permissions("agent_getActivity", &[SessionPermission::ReadAccount]));
    }
}
