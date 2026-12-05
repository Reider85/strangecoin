//! ACP lifecycle state machine (AI-P08, ADR-0030 Amendment A).
//!
//! Pure transition rules plus neutral seams; the RocksDB implementation
//! lives in the node monolith (`src/storage/acp_lifecycle.rs`). No wall
//! clock and no RNG: heights arrive from the caller (block height only).

use crate::protocol::acp::{canonical_json, AgentId};
use serde_json::Value;

/// Canonical version of the persisted lifecycle record.
pub const LIFECYCLE_VERSION: u8 = 1;

/// States of one escrowed task (ADR-0030 Amendment A).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LifecycleState {
    Negotiated,
    Tasked,
    Settled,
    Revoked,
    Timeout,
}

impl LifecycleState {
    /// Stable tag used by the node-side binary codec.
    pub fn as_tag(self) -> u8 {
        match self {
            LifecycleState::Negotiated => 0,
            LifecycleState::Tasked => 1,
            LifecycleState::Settled => 2,
            LifecycleState::Revoked => 3,
            LifecycleState::Timeout => 4,
        }
    }

    /// Strict decode of a persisted tag.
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

/// `task_hash = blake3(canonical_json(task_spec))` — `ACP_TASK` has no
/// dedicated hash field, so the canonical task JSON is the identity.
pub fn task_hash(task_spec: &Value) -> [u8; 32] {
    *blake3::hash(&canonical_json(task_spec)).as_bytes()
}

/// Key of one task: ordered agent pair plus the canonical task hash.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LifecycleKey {
    pub agent_id_a: AgentId,
    pub agent_id_b: AgentId,
    pub task_hash: [u8; 32],
}

impl LifecycleKey {
    pub fn new(agent_id_a: AgentId, agent_id_b: AgentId, task_hash: [u8; 32]) -> Self {
        Self {
            agent_id_a,
            agent_id_b,
            task_hash,
        }
    }
}

/// Persisted state of one ACP task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleRecord {
    pub key: LifecycleKey,
    pub state: LifecycleState,
    /// Deposit txid, present from TASK onward.
    pub escrow_txid: Option<[u8; 32]>,
    /// `blake3(deposit_calldata)[0..8]`, present from TASK onward.
    pub id_bytes: Option<[u8; 8]>,
    /// Deadline from the verified on-chain deposit.
    pub deadline_block: u64,
    /// Height of the first recorded transition.
    pub created_height: u64,
    /// Height of the latest transition.
    pub updated_height: u64,
}

impl LifecycleRecord {
    fn negotiated(key: LifecycleKey, height: u64) -> Self {
        Self {
            key,
            state: LifecycleState::Negotiated,
            escrow_txid: None,
            id_bytes: None,
            deadline_block: 0,
            created_height: height,
            updated_height: height,
        }
    }
}

/// A transition attempt; every field is message- or chain-derived.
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

/// Why a transition was refused — a typed local error, never peer-scored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleError {
    /// No `TASKED` record exists for the escrow referenced by SETTLE/REVOKE.
    MissingTask,
    /// The escrow txid does not match the recorded task.
    EscrowMismatch,
    /// The escrow id does not match the recorded task.
    EscrowIdMismatch,
    /// The transition is not reachable from the current state.
    InvalidTransition {
        from: Option<LifecycleState>,
        to: LifecycleState,
    },
    /// A timeout sweep ran at or before the deposit deadline.
    DeadlineNotPassed,
    /// Local store failure — fail-closed, no peer penalty.
    Store(String),
}

impl std::fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LifecycleError::MissingTask => write!(f, "no tasked escrow for this txid"),
            LifecycleError::EscrowMismatch => write!(f, "escrow txid belongs to another task"),
            LifecycleError::EscrowIdMismatch => write!(f, "escrow id belongs to another task"),
            LifecycleError::InvalidTransition { from, to } => {
                write!(f, "invalid lifecycle transition {from:?} -> {to:?}")
            }
            LifecycleError::DeadlineNotPassed => write!(f, "deadline has not passed"),
            LifecycleError::Store(err) => write!(f, "lifecycle store: {err}"),
        }
    }
}

impl std::error::Error for LifecycleError {}

fn advance(mut record: LifecycleRecord, to: LifecycleState, height: u64) -> LifecycleRecord {
    record.state = to;
    record.updated_height = height;
    record
}

/// Pure transition table. `current` is `None` when no record exists yet.
pub fn transition(
    current: Option<&LifecycleRecord>,
    key: &LifecycleKey,
    event: LifecycleEvent,
) -> Result<LifecycleRecord, LifecycleError> {
    match event {
        LifecycleEvent::Negotiated { height } => match current {
            None => Ok(LifecycleRecord::negotiated(key.clone(), height)),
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

/// Persistence seam implemented by the node over the RocksDB `meta` CF.
pub trait AcpLifecycleStore: Send + Sync {
    fn get(&self, key: &LifecycleKey) -> Result<Option<LifecycleRecord>, String>;
    /// O(1) reverse lookup used by SETTLE/REVOKE (they name only the txid).
    fn get_by_txid(&self, txid: &[u8; 32]) -> Result<Option<LifecycleRecord>, String>;
    /// Write the record and its txid index in one atomic batch.
    fn put(&self, record: &LifecycleRecord) -> Result<(), String>;
    /// `TASKED` records past their deadline, ordered by `(key, txid)`.
    fn timed_out_candidates(&self, height: u64) -> Result<Vec<LifecycleRecord>, String>;
}

/// Submits the automatic `EscrowVault.refund_timeout` call for a swept task.
pub trait AcpTimeoutRefund: Send + Sync {
    fn refund_timeout(&self, record: &LifecycleRecord) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(seed: u8) -> LifecycleKey {
        LifecycleKey::new(
            AgentId([seed; 33]),
            AgentId([seed.wrapping_add(1); 33]),
            [seed.wrapping_add(2); 32],
        )
    }

    #[test]
    fn happy_path_transitions() {
        let k = key(1);
        let negotiated = transition(None, &k, LifecycleEvent::Negotiated { height: 1 }).unwrap();
        assert_eq!(negotiated.state, LifecycleState::Negotiated);
        let tasked = transition(
            Some(&negotiated),
            &k,
            LifecycleEvent::Tasked {
                escrow_txid: [3; 32],
                id_bytes: [4; 8],
                deadline_block: 100,
                height: 5,
            },
        )
        .unwrap();
        assert_eq!(tasked.state, LifecycleState::Tasked);
        assert_eq!(tasked.id_bytes, Some([4; 8]));
        let settled = transition(
            Some(&tasked),
            &k,
            LifecycleEvent::Settled {
                escrow_txid: [3; 32],
                id_bytes: [4; 8],
                height: 6,
            },
        )
        .unwrap();
        assert_eq!(settled.state, LifecycleState::Settled);
        assert_eq!(
            transition(Some(&settled), &k, LifecycleEvent::Negotiated { height: 7 }),
            Err(LifecycleError::InvalidTransition {
                from: Some(LifecycleState::Settled),
                to: LifecycleState::Negotiated,
            })
        );
    }

    #[test]
    fn unreachable_and_foreign_transitions_are_rejected() {
        let k = key(1);
        assert_eq!(
            transition(
                None,
                &k,
                LifecycleEvent::Settled {
                    escrow_txid: [3; 32],
                    id_bytes: [4; 8],
                    height: 1,
                }
            ),
            Err(LifecycleError::MissingTask)
        );
        let tasked = transition(
            None,
            &k,
            LifecycleEvent::Tasked {
                escrow_txid: [3; 32],
                id_bytes: [4; 8],
                deadline_block: 100,
                height: 5,
            },
        )
        .unwrap();
        assert_eq!(
            transition(
                Some(&tasked),
                &k,
                LifecycleEvent::Settled {
                    escrow_txid: [9; 32],
                    id_bytes: [4; 8],
                    height: 6,
                }
            ),
            Err(LifecycleError::EscrowMismatch)
        );
        assert_eq!(
            transition(
                Some(&tasked),
                &k,
                LifecycleEvent::Settled {
                    escrow_txid: [3; 32],
                    id_bytes: [9; 8],
                    height: 6,
                }
            ),
            Err(LifecycleError::EscrowIdMismatch)
        );
        // Double settle: the second event starts from a SETTLED record.
        let settled = transition(
            Some(&tasked),
            &k,
            LifecycleEvent::Settled {
                escrow_txid: [3; 32],
                id_bytes: [4; 8],
                height: 6,
            },
        )
        .unwrap();
        assert!(matches!(
            transition(
                Some(&settled),
                &k,
                LifecycleEvent::Settled {
                    escrow_txid: [3; 32],
                    id_bytes: [4; 8],
                    height: 7,
                }
            ),
            Err(LifecycleError::InvalidTransition { .. })
        ));
        assert_eq!(
            transition(
                Some(&tasked),
                &k,
                LifecycleEvent::TimedOut {
                    escrow_txid: [3; 32],
                    height: 100,
                }
            ),
            Err(LifecycleError::DeadlineNotPassed)
        );
    }

    #[test]
    fn tags_roundtrip_and_task_hash_is_canonical() {
        for state in [
            LifecycleState::Negotiated,
            LifecycleState::Tasked,
            LifecycleState::Settled,
            LifecycleState::Revoked,
            LifecycleState::Timeout,
        ] {
            assert_eq!(LifecycleState::from_tag(state.as_tag()), Some(state));
        }
        assert_eq!(LifecycleState::from_tag(255), None);
        let mut a = serde_json::json!({"b": 1, "a": 2});
        let mut b = serde_json::json!({"a": 2, "b": 1});
        assert_eq!(task_hash(&a), task_hash(&b));
        a["c"] = serde_json::json!(3);
        assert_ne!(task_hash(&a), task_hash(&b));
        b["c"] = serde_json::json!(3);
        assert_eq!(task_hash(&a), task_hash(&b));
    }
}
