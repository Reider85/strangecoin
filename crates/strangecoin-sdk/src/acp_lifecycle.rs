//! Client-side ACP lifecycle mirror (AI-P09). Heights are injected by the
//! caller; no clock, no RNG, no I/O — the same transition table as the node's
//! AI-P08 state machine, held in memory for one agent runtime.

use std::collections::BTreeMap;

use serde_json::Value;
use strangecoin_net::protocol::acp::canonical_json;
use strangecoin_net::AgentId;

pub const CLIENT_LIFECYCLE_VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LifecycleState {
    Negotiated,
    Tasked,
    Settled,
    Revoked,
    Timeout,
}

impl LifecycleState {
    pub fn as_tag(self) -> u8 {
        match self {
            LifecycleState::Negotiated => 0,
            LifecycleState::Tasked => 1,
            LifecycleState::Settled => 2,
            LifecycleState::Revoked => 3,
            LifecycleState::Timeout => 4,
        }
    }

    pub fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(LifecycleState::Negotiated),
            1 => Some(LifecycleState::Tasked),
            2 => Some(LifecycleState::Settled),
            3 => Some(LifecycleState::Revoked),
            4 => Some(LifecycleState::Timeout),
            _ => None,
        }
    }
}

pub fn task_hash(task_spec: &Value) -> [u8; 32] {
    *blake3::hash(&canonical_json(task_spec)).as_bytes()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TaskKey {
    pub agent_id_a: AgentId,
    pub agent_id_b: AgentId,
    pub task_hash: [u8; 32],
}

impl TaskKey {
    pub fn new(agent_id_a: AgentId, agent_id_b: AgentId, task_hash: [u8; 32]) -> Self {
        Self {
            agent_id_a,
            agent_id_b,
            task_hash,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleRecord {
    pub key: TaskKey,
    pub state: LifecycleState,
    pub escrow_txid: Option<[u8; 32]>,
    pub id_bytes: Option<[u8; 8]>,
    pub deadline_block: u64,
    pub created_height: u64,
    pub updated_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleEvent {
    Negotiated {
        height: u64,
    },
    Tasked {
        escrow_txid: [u8; 32],
        id_bytes: [u8; 8],
        deadline_block: u64,
        height: u64,
    },
    Settled {
        escrow_txid: [u8; 32],
        id_bytes: [u8; 8],
        height: u64,
    },
    Revoked {
        escrow_txid: [u8; 32],
        id_bytes: [u8; 8],
        height: u64,
    },
    TimedOut {
        escrow_txid: [u8; 32],
        height: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LifecycleError {
    #[error("no tasked escrow for this txid")]
    MissingTask,
    #[error("escrow txid belongs to another task")]
    EscrowMismatch,
    #[error("escrow id belongs to another task")]
    EscrowIdMismatch,
    #[error("invalid lifecycle transition {from:?} -> {to:?}")]
    InvalidTransition {
        from: Option<LifecycleState>,
        to: LifecycleState,
    },
    #[error("deadline has not passed")]
    DeadlineNotPassed,
}

fn advance(mut record: LifecycleRecord, to: LifecycleState, height: u64) -> LifecycleRecord {
    record.state = to;
    record.updated_height = height;
    record
}

pub fn transition(
    current: Option<&LifecycleRecord>,
    key: &TaskKey,
    event: LifecycleEvent,
) -> Result<LifecycleRecord, LifecycleError> {
    match event {
        LifecycleEvent::Negotiated { height } => match current {
            None => Ok(LifecycleRecord {
                key: key.clone(),
                state: LifecycleState::Negotiated,
                escrow_txid: None,
                id_bytes: None,
                deadline_block: 0,
                created_height: height,
                updated_height: height,
            }),
            Some(record) if record.state == LifecycleState::Negotiated => Ok(record.clone()),
            Some(record) => Err(LifecycleError::InvalidTransition {
                from: Some(record.state),
                to: LifecycleState::Negotiated,
            }),
        },
        LifecycleEvent::Tasked {
            escrow_txid,
            id_bytes,
            deadline_block,
            height,
        } => {
            if let Some(record) = current {
                if record.state != LifecycleState::Negotiated {
                    return Err(LifecycleError::InvalidTransition {
                        from: Some(record.state),
                        to: LifecycleState::Tasked,
                    });
                }
                let mut next = record.clone();
                next.escrow_txid = Some(escrow_txid);
                next.id_bytes = Some(id_bytes);
                next.deadline_block = deadline_block;
                Ok(advance(next, LifecycleState::Tasked, height))
            } else {
                Ok(LifecycleRecord {
                    key: key.clone(),
                    state: LifecycleState::Tasked,
                    escrow_txid: Some(escrow_txid),
                    id_bytes: Some(id_bytes),
                    deadline_block,
                    created_height: height,
                    updated_height: height,
                })
            }
        }
        LifecycleEvent::Settled {
            escrow_txid,
            id_bytes,
            height,
        } => {
            let record = current.ok_or(LifecycleError::MissingTask)?;
            check_tasked(record, escrow_txid, Some(id_bytes))?;
            Ok(advance(record.clone(), LifecycleState::Settled, height))
        }
        LifecycleEvent::Revoked {
            escrow_txid,
            id_bytes,
            height,
        } => {
            let record = current.ok_or(LifecycleError::MissingTask)?;
            check_tasked(record, escrow_txid, Some(id_bytes))?;
            Ok(advance(record.clone(), LifecycleState::Revoked, height))
        }
        LifecycleEvent::TimedOut {
            escrow_txid,
            height,
        } => {
            let record = current.ok_or(LifecycleError::MissingTask)?;
            check_tasked(record, escrow_txid, None)?;
            if height <= record.deadline_block {
                return Err(LifecycleError::DeadlineNotPassed);
            }
            Ok(advance(record.clone(), LifecycleState::Timeout, height))
        }
    }
}

fn check_tasked(
    record: &LifecycleRecord,
    escrow_txid: [u8; 32],
    id_bytes: Option<[u8; 8]>,
) -> Result<(), LifecycleError> {
    if record.state != LifecycleState::Tasked {
        return Err(LifecycleError::InvalidTransition {
            from: Some(record.state),
            to: LifecycleState::Settled,
        });
    }
    if record.escrow_txid != Some(escrow_txid) {
        return Err(LifecycleError::EscrowMismatch);
    }
    if let Some(id) = id_bytes {
        if record.id_bytes != Some(id) {
            return Err(LifecycleError::EscrowIdMismatch);
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct ClientLifecycle {
    records: BTreeMap<TaskKey, LifecycleRecord>,
}

impl ClientLifecycle {
    pub fn apply(
        &mut self,
        key: TaskKey,
        event: LifecycleEvent,
    ) -> Result<LifecycleRecord, LifecycleError> {
        let next = transition(self.records.get(&key), &key, event)?;
        self.records.insert(key, next.clone());
        Ok(next)
    }

    pub fn get(&self, key: &TaskKey) -> Option<&LifecycleRecord> {
        self.records.get(key)
    }

    pub fn records_sorted(&self) -> Vec<&LifecycleRecord> {
        self.records.values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_mirror_the_node_table() {
        let a = AgentId([2u8; 33]);
        let b = AgentId([3u8; 33]);
        let key = TaskKey::new(a, b, [9u8; 32]);
        let mut state = ClientLifecycle::default();
        state
            .apply(key.clone(), LifecycleEvent::Negotiated { height: 1 })
            .unwrap();
        state
            .apply(
                key.clone(),
                LifecycleEvent::Tasked {
                    escrow_txid: [7u8; 32],
                    id_bytes: [1u8; 8],
                    deadline_block: 10,
                    height: 2,
                },
            )
            .unwrap();
        assert_eq!(state.get(&key).unwrap().state, LifecycleState::Tasked);
        assert!(matches!(
            state.apply(
                key.clone(),
                LifecycleEvent::TimedOut {
                    escrow_txid: [7u8; 32],
                    height: 10
                }
            ),
            Err(LifecycleError::DeadlineNotPassed)
        ));
        state
            .apply(
                key.clone(),
                LifecycleEvent::Settled {
                    escrow_txid: [7u8; 32],
                    id_bytes: [1u8; 8],
                    height: 3,
                },
            )
            .unwrap();
        assert_eq!(state.get(&key).unwrap().state, LifecycleState::Settled);
        assert!(matches!(
            state.apply(
                key,
                LifecycleEvent::Revoked {
                    escrow_txid: [7u8; 32],
                    id_bytes: [1u8; 8],
                    height: 4,
                }
            ),
            Err(LifecycleError::InvalidTransition { .. })
        ));
    }

    #[test]
    fn task_hash_is_canonical_and_state_tags_round_trip() {
        assert_eq!(
            task_hash(&serde_json::json!({"b": 1, "a": 2})),
            task_hash(&serde_json::json!({"a": 2, "b": 1}))
        );
        for state in [
            LifecycleState::Negotiated,
            LifecycleState::Tasked,
            LifecycleState::Settled,
            LifecycleState::Revoked,
            LifecycleState::Timeout,
        ] {
            assert_eq!(LifecycleState::from_tag(state.as_tag()), Some(state));
        }
    }
}
