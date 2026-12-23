//! Pure Account Abstraction UX helpers (S5-ui-P02, ADR-0036 Amendment G).
//!
//! No clock, RNG or I/O: session-key scope/TTL are block-height based, and
//! recovery readiness is a threshold over distinct guardian approvals. The
//! same rules are enforced by `strangecoin_core::aa` on the node side; this
//! module keeps the headless UI crate free of a `strangecoin-core` dependency.

use crate::backend::{RecoveryGuardian, RecoveryState, SessionKeyRecord};

pub const USEROP_STATES: [&str; 5] = ["submitted", "pooled", "bundled", "included", "rejected"];

pub fn userop_state_rank(state: &str) -> Option<u8> {
    USEROP_STATES
        .iter()
        .position(|candidate| *candidate == state)
        .map(|index| index as u8)
}

/// A delegated key is active only inside its inclusive height window and when
/// it has not been revoked.
pub fn session_key_active(record: &SessionKeyRecord, height: u64) -> bool {
    !record.revoked && height >= record.created_height && height <= record.valid_until_height
}

/// `(target, method, height)` scope check mirroring `core::aa::session_key_in_scope`.
pub fn session_key_scope_ok(
    record: &SessionKeyRecord,
    target: &str,
    method: &str,
    height: u64,
) -> bool {
    session_key_active(record, height)
        && record.target == target
        && record.method.eq_ignore_ascii_case(method)
}

/// Guardian threshold check over distinct approved guardians.
pub fn recovery_ready(state: &RecoveryState) -> bool {
    state.available
        && state.threshold > 0
        && state.threshold as usize <= state.guardians.len()
        && distinct_approvals(&state.guardians) >= state.threshold as usize
}

pub fn distinct_approvals(guardians: &[RecoveryGuardian]) -> usize {
    guardians.iter().filter(|g| g.approved).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SessionKeyRecord {
        SessionKeyRecord {
            id: "sk-1".into(),
            label: "agent".into(),
            target: "0x08".into(),
            method: "a9059cbb".into(),
            created_height: 10,
            valid_until_height: 20,
            revoked: false,
            txid: None,
        }
    }

    #[test]
    fn session_key_scope_is_height_bounded() {
        let record = key();
        assert!(session_key_scope_ok(&record, "0x08", "A9059CBB", 20));
        assert!(!session_key_scope_ok(&record, "0x08", "a9059cbb", 21));
        assert!(!session_key_scope_ok(&record, "0x08", "a9059cbb", 9));
        assert!(!session_key_scope_ok(&record, "0x07", "a9059cbb", 15));
        assert!(!session_key_scope_ok(&record, "0x08", "deadbeef", 15));
        let mut revoked = record;
        revoked.revoked = true;
        assert!(!session_key_active(&revoked, 15));
    }

    #[test]
    fn recovery_threshold_counts_distinct_guardians() {
        let state = RecoveryState {
            guardians: vec![
                RecoveryGuardian {
                    address: "sc1a".into(),
                    approved: true,
                },
                RecoveryGuardian {
                    address: "sc1b".into(),
                    approved: true,
                },
                RecoveryGuardian {
                    address: "sc1c".into(),
                    approved: false,
                },
            ],
            threshold: 2,
            approvals: 2,
            available: true,
        };
        assert!(recovery_ready(&state));
        let mut short = state.clone();
        short.guardians[2].approved = false;
        short.threshold = 3;
        assert!(!recovery_ready(&short));
        short.available = false;
        assert!(!recovery_ready(&short));
    }

    #[test]
    fn userop_state_ranks_are_stable() {
        assert_eq!(userop_state_rank("submitted"), Some(0));
        assert_eq!(userop_state_rank("included"), Some(3));
        assert_eq!(userop_state_rank("rejected"), Some(4));
        assert_eq!(userop_state_rank("unknown"), None);
    }
}
