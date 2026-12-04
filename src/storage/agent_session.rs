//! AI-P06 agent auth/batch persistence over the RocksDB `meta` CF.
//!
//! Keys are literal string sub-spaces (ADR-0024 `meta` CF has no tag byte):
//! `agent/session/<id>`, `agent/challenge/<id>` and `agent/batch/<id>`.
//! Values use a small canonical binary codec (BE heights, length-prefixed
//! UTF-8, fixed agent ids) so a reopen reproduces byte-identical records.
//! No wall clock enters any TTL decision — expiry is always a height.

use std::sync::Arc;

use async_trait::async_trait;
use strangecoin_api::context::{BatchRecord, BatchStore, ChallengeRecord, ChallengeSink};
use strangecoin_api::error::{AgentError, AgentResult};
use strangecoin_api::session::{
    AgentSession, AgentSessionStore, SessionMetadata, SessionPermission,
};
use strangecoin_core::types::AgentId;

use crate::storage::{meta_key, Cf, StorageEngine, META_TIP_HEIGHT};

const VERSION: u8 = 1;
const SESSION_PREFIX: &str = "agent/session/";
const CHALLENGE_PREFIX: &str = "agent/challenge/";
const BATCH_PREFIX: &str = "agent/batch/";

fn err(detail: impl std::fmt::Display) -> AgentError {
    AgentError::InternalError(format!("agent meta cf: {detail}"))
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn take_bytes<'a>(raw: &'a [u8], cursor: &mut usize) -> AgentResult<&'a [u8]> {
    if raw.len() < *cursor + 4 {
        return Err(err("truncated length prefix"));
    }
    let len = u32::from_le_bytes(raw[*cursor..*cursor + 4].try_into().expect("4 bytes")) as usize;
    *cursor += 4;
    if raw.len() < *cursor + len {
        return Err(err("truncated value"));
    }
    let value = &raw[*cursor..*cursor + len];
    *cursor += len;
    Ok(value)
}

fn take_u64(raw: &[u8], cursor: &mut usize) -> AgentResult<u64> {
    if raw.len() < *cursor + 8 {
        return Err(err("truncated u64"));
    }
    let value = u64::from_be_bytes(raw[*cursor..*cursor + 8].try_into().expect("8 bytes"));
    *cursor += 8;
    Ok(value)
}

fn take_u32(raw: &[u8], cursor: &mut usize) -> AgentResult<u32> {
    if raw.len() < *cursor + 4 {
        return Err(err("truncated u32"));
    }
    let value = u32::from_le_bytes(raw[*cursor..*cursor + 4].try_into().expect("4 bytes"));
    *cursor += 4;
    Ok(value)
}

fn tag(permission: &SessionPermission) -> u8 {
    match permission {
        SessionPermission::ReadAccount => 1,
        SessionPermission::SubmitTransaction => 2,
        SessionPermission::ManageBatches => 3,
        SessionPermission::SponsorTransactions => 4,
        SessionPermission::ReadActivity => 5,
        SessionPermission::ManageSessions => 6,
        SessionPermission::FullAccess => 7,
    }
}

fn untag(byte: u8) -> AgentResult<SessionPermission> {
    Ok(match byte {
        1 => SessionPermission::ReadAccount,
        2 => SessionPermission::SubmitTransaction,
        3 => SessionPermission::ManageBatches,
        4 => SessionPermission::SponsorTransactions,
        5 => SessionPermission::ReadActivity,
        6 => SessionPermission::ManageSessions,
        7 => SessionPermission::FullAccess,
        other => return Err(err(format!("unknown permission tag {other}"))),
    })
}

fn encode_session(session: &AgentSession) -> AgentResult<Vec<u8>> {
    let mut out = vec![VERSION];
    out.extend_from_slice(&session.agent_id.0);
    out.extend_from_slice(&session.created_at_height.unwrap_or(0).to_be_bytes());
    out.extend_from_slice(&session.expires_at_height.unwrap_or(0).to_be_bytes());
    if session.permissions.len() > u8::MAX as usize {
        return Err(err("too many permissions"));
    }
    out.push(session.permissions.len() as u8);
    for permission in &session.permissions {
        out.push(tag(permission));
    }
    out.extend_from_slice(&(session.metadata.max_batch_size as u32).to_le_bytes());
    out.extend_from_slice(&(session.metadata.rate_limit_per_minute as u32).to_le_bytes());
    match &session.metadata.ip_address {
        Some(value) => {
            out.push(1);
            put_bytes(&mut out, value.as_bytes());
        }
        None => out.push(0),
    }
    match &session.metadata.user_agent {
        Some(value) => {
            out.push(1);
            put_bytes(&mut out, value.as_bytes());
        }
        None => out.push(0),
    }
    Ok(out)
}

fn decode_session(id: &str, raw: &[u8]) -> AgentResult<AgentSession> {
    let mut cursor = 0;
    if raw.first() != Some(&VERSION) {
        return Err(err(format!(
            "unsupported session version: {:?}",
            raw.first()
        )));
    }
    cursor += 1;
    if raw.len() < cursor + 33 {
        return Err(err("truncated agent id"));
    }
    let mut pubkey = [0u8; 33];
    pubkey.copy_from_slice(&raw[cursor..cursor + 33]);
    cursor += 33;
    let created = take_u64(raw, &mut cursor)?;
    let expires = take_u64(raw, &mut cursor)?;
    let count = *raw
        .get(cursor)
        .ok_or_else(|| err("missing permission count"))? as usize;
    cursor += 1;
    if raw.len() < cursor + count {
        return Err(err("truncated permissions"));
    }
    let permissions = raw[cursor..cursor + count]
        .iter()
        .map(|byte| untag(*byte))
        .collect::<AgentResult<Vec<_>>>()?;
    cursor += count;
    let max_batch_size = take_u32(raw, &mut cursor)? as usize;
    let rate_limit_per_minute = take_u32(raw, &mut cursor)? as usize;
    let optional_string = |cursor: &mut usize| -> AgentResult<Option<String>> {
        let flag = *raw.get(*cursor).ok_or_else(|| err("missing string flag"))?;
        *cursor += 1;
        if flag == 0 {
            return Ok(None);
        }
        if flag != 1 {
            return Err(err(format!("invalid string flag {flag}")));
        }
        let bytes = take_bytes(raw, cursor)?;
        String::from_utf8(bytes.to_vec())
            .map(Some)
            .map_err(|_| err("invalid utf-8"))
    };
    let ip_address = optional_string(&mut cursor)?;
    let user_agent = optional_string(&mut cursor)?;
    if cursor != raw.len() {
        return Err(err("trailing session bytes"));
    }
    Ok(AgentSession::new_at_height(
        id.to_owned(),
        AgentId(pubkey),
        permissions,
        expires.saturating_sub(created).max(1),
        created,
        SessionMetadata {
            ip_address,
            user_agent,
            max_batch_size,
            rate_limit_per_minute,
        },
    ))
}

fn encode_challenge(record: &ChallengeRecord) -> AgentResult<Vec<u8>> {
    let expires = record
        .expires_at_height
        .ok_or_else(|| err("challenge has no height TTL"))?;
    let mut out = vec![VERSION];
    out.extend_from_slice(&record.agent_pubkey);
    out.extend_from_slice(&record.challenge);
    out.extend_from_slice(&record.created_height.to_be_bytes());
    out.extend_from_slice(&expires.to_be_bytes());
    Ok(out)
}

fn decode_challenge(id: &str, raw: &[u8]) -> AgentResult<ChallengeRecord> {
    let mut cursor = 0;
    if raw.first() != Some(&VERSION) || raw.len() != 1 + 33 + 32 + 8 + 8 {
        return Err(err(format!("bad challenge record length {}", raw.len())));
    }
    cursor += 1;
    let mut pubkey = [0u8; 33];
    pubkey.copy_from_slice(&raw[cursor..cursor + 33]);
    cursor += 33;
    let mut challenge = [0u8; 32];
    challenge.copy_from_slice(&raw[cursor..cursor + 32]);
    cursor += 32;
    let created_height = take_u64(raw, &mut cursor)?;
    let expires_at_height = take_u64(raw, &mut cursor)?;
    Ok(ChallengeRecord {
        challenge_id: id.to_owned(),
        agent_pubkey: pubkey,
        challenge,
        expires_at: strangecoin_api::context::far_future_datetime(),
        created_height,
        expires_at_height: Some(expires_at_height),
    })
}

fn encode_batch(record: &BatchRecord) -> AgentResult<Vec<u8>> {
    let mut out = vec![VERSION];
    put_bytes(&mut out, record.session_id.as_bytes());
    out.extend_from_slice(&record.agent_id.0);
    out.extend_from_slice(&record.created_height.to_be_bytes());
    put_bytes(&mut out, record.outer_txid.as_bytes());
    out.extend_from_slice(&(record.txids.len() as u32).to_le_bytes());
    for txid in &record.txids {
        put_bytes(&mut out, txid.as_bytes());
    }
    out.extend_from_slice(&(record.entry_count as u32).to_le_bytes());
    Ok(out)
}

fn decode_batch(id: &str, raw: &[u8]) -> AgentResult<BatchRecord> {
    let mut cursor = 0;
    if raw.first() != Some(&VERSION) {
        return Err(err("unsupported batch record version"));
    }
    cursor += 1;
    let session_id = String::from_utf8(take_bytes(raw, &mut cursor)?.to_vec())
        .map_err(|_| err("invalid session id"))?;
    if raw.len() < cursor + 33 {
        return Err(err("truncated batch agent id"));
    }
    let mut pubkey = [0u8; 33];
    pubkey.copy_from_slice(&raw[cursor..cursor + 33]);
    cursor += 33;
    let created_height = take_u64(raw, &mut cursor)?;
    let outer_txid = String::from_utf8(take_bytes(raw, &mut cursor)?.to_vec())
        .map_err(|_| err("invalid outer txid"))?;
    let count = take_u32(raw, &mut cursor)? as usize;
    if count > 64 {
        return Err(err("batch txid count exceeds cap"));
    }
    let mut txids = Vec::with_capacity(count);
    for _ in 0..count {
        txids.push(
            String::from_utf8(take_bytes(raw, &mut cursor)?.to_vec())
                .map_err(|_| err("invalid derived txid"))?,
        );
    }
    let entry_count = take_u32(raw, &mut cursor)? as usize;
    if cursor != raw.len() {
        return Err(err("trailing batch bytes"));
    }
    Ok(BatchRecord {
        batch_id: id.to_owned(),
        session_id,
        agent_id: AgentId(pubkey),
        created_height,
        outer_txid,
        txids,
        entry_count,
    })
}

fn height_now(engine: &dyn StorageEngine) -> AgentResult<u64> {
    Ok(engine
        .get(Cf::Meta, &meta_key(META_TIP_HEIGHT))
        .map_err(err)?
        .map(|bytes| {
            bytes
                .as_slice()
                .try_into()
                .map(u64::from_be_bytes)
                .unwrap_or(0)
        })
        .unwrap_or(0))
}

/// Height-based session store over the `meta` CF.
pub struct MetaSessionStore {
    engine: Arc<dyn StorageEngine>,
}

impl MetaSessionStore {
    pub fn new(engine: Arc<dyn StorageEngine>) -> Self {
        MetaSessionStore { engine }
    }

    fn key(id: &str) -> Vec<u8> {
        meta_key(&format!("{SESSION_PREFIX}{id}"))
    }
}

#[async_trait]
impl AgentSessionStore for MetaSessionStore {
    async fn store_session(&self, session: AgentSession) -> AgentResult<()> {
        self.engine
            .put(
                Cf::Meta,
                &Self::key(&session.session_id),
                &encode_session(&session)?,
            )
            .map_err(err)
    }

    async fn get_session(&self, session_id: &str) -> AgentResult<Option<AgentSession>> {
        let Some(raw) = self
            .engine
            .get(Cf::Meta, &Self::key(session_id))
            .map_err(err)?
        else {
            return Ok(None);
        };
        let session = decode_session(session_id, &raw)?;
        if session.is_expired_at(height_now(self.engine.as_ref())?) {
            return Err(AgentError::SessionExpired(session_id.to_owned()));
        }
        Ok(Some(session))
    }

    async fn delete_session(&self, session_id: &str) -> AgentResult<()> {
        self.engine
            .delete(Cf::Meta, &Self::key(session_id))
            .map_err(err)
    }

    async fn list_sessions(&self, agent_id: &AgentId) -> AgentResult<Vec<AgentSession>> {
        let height = height_now(self.engine.as_ref())?;
        let mut out = Vec::new();
        for (key, value) in self
            .engine
            .iterate_prefix(Cf::Meta, SESSION_PREFIX.as_bytes())
            .map_err(err)?
        {
            let id = String::from_utf8_lossy(&key[SESSION_PREFIX.len()..]).into_owned();
            let session = decode_session(&id, &value)?;
            if session.agent_id == *agent_id && !session.is_expired_at(height) {
                out.push(session);
            }
        }
        out.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        Ok(out)
    }

    async fn cleanup_expired_sessions(&self) -> AgentResult<usize> {
        let height = height_now(self.engine.as_ref())?;
        let mut expired = Vec::new();
        for (key, value) in self
            .engine
            .iterate_prefix(Cf::Meta, SESSION_PREFIX.as_bytes())
            .map_err(err)?
        {
            if let Ok(session) = decode_session("", &value) {
                if session.is_expired_at(height) {
                    expired.push(key);
                }
            }
        }
        for key in &expired {
            self.engine.delete(Cf::Meta, key).map_err(err)?;
        }
        Ok(expired.len())
    }
}

/// Durable, single-use challenge sink over the `meta` CF.
pub struct MetaChallengeSink {
    engine: Arc<dyn StorageEngine>,
}

impl MetaChallengeSink {
    pub fn new(engine: Arc<dyn StorageEngine>) -> Self {
        MetaChallengeSink { engine }
    }

    fn key(id: &str) -> Vec<u8> {
        meta_key(&format!("{CHALLENGE_PREFIX}{id}"))
    }
}

#[async_trait]
impl ChallengeSink for MetaChallengeSink {
    async fn put(&self, record: &ChallengeRecord) -> AgentResult<()> {
        self.engine
            .put(
                Cf::Meta,
                &Self::key(&record.challenge_id),
                &encode_challenge(record)?,
            )
            .map_err(err)
    }

    async fn take(&self, id: &str) -> AgentResult<Option<ChallengeRecord>> {
        let key = Self::key(id);
        let Some(raw) = self.engine.get(Cf::Meta, &key).map_err(err)? else {
            return Ok(None);
        };
        let record = decode_challenge(id, &raw)?;
        self.engine.delete(Cf::Meta, &key).map_err(err)?;
        Ok(Some(record))
    }

    async fn sweep(&self, height: u64) -> AgentResult<usize> {
        let mut expired = Vec::new();
        for (key, value) in self
            .engine
            .iterate_prefix(Cf::Meta, CHALLENGE_PREFIX.as_bytes())
            .map_err(err)?
        {
            if decode_challenge("", &value)
                .map(|record| record.expires_at_height.is_some_and(|h| height >= h))
                .unwrap_or(true)
            {
                expired.push(key);
            }
        }
        for key in &expired {
            self.engine.delete(Cf::Meta, key).map_err(err)?;
        }
        Ok(expired.len())
    }
}

/// Durable batch records over the `meta` CF (status/receipts source).
pub struct MetaBatchStore {
    engine: Arc<dyn StorageEngine>,
}

impl MetaBatchStore {
    pub fn new(engine: Arc<dyn StorageEngine>) -> Self {
        MetaBatchStore { engine }
    }

    fn key(id: &str) -> Vec<u8> {
        meta_key(&format!("{BATCH_PREFIX}{id}"))
    }
}

#[async_trait]
impl BatchStore for MetaBatchStore {
    async fn put(&self, record: &BatchRecord) -> AgentResult<()> {
        self.engine
            .put(
                Cf::Meta,
                &Self::key(&record.batch_id),
                &encode_batch(record)?,
            )
            .map_err(err)
    }

    async fn get(&self, batch_id: &str) -> AgentResult<Option<BatchRecord>> {
        let Some(raw) = self
            .engine
            .get(Cf::Meta, &Self::key(batch_id))
            .map_err(err)?
        else {
            return Ok(None);
        };
        decode_batch(batch_id, &raw).map(Some)
    }
}
