//! UserOperation pure admission rules (S5-core-P05, ADR-0041, SCIP-0006).
//!
//! The canonical codec and the consensus-adjacent checks live in `crate::aa`;
//! this module supplies the node-pool admission context used through
//! [`MempoolTrait`](super::MempoolTrait) without pulling any I/O into core.

use crate::aa::{user_op_hash, validate_user_op_admission, UserOperation};

/// Context passed to `UserOperationMempool::insert`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserOpAdmission {
    pub base_fee: u64,
    pub fee_active: bool,
    /// Recorded paymaster deposit (`0` when the op has no paymaster).
    pub deposit: u64,
    /// SCIP-6 active at the current height (`consensus_version >= 5`).
    pub active: bool,
}

/// Typed admission failure (kept separate from node error types).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UserOpAdmissionError {
    #[error("account abstraction is not active at this height")]
    NotActive,
    #[error("invalid UserOperation: {0}")]
    Invalid(#[from] crate::aa::UserOpError),
    #[error("duplicate UserOperation (hash replay)")]
    Duplicate,
    #[error("UserOperation pool is full")]
    PoolFull,
    #[error("UserOperation RBF replacement limit reached")]
    RbfReplacementLimit,
}

/// Identity of a UserOperation in the pool (separate namespace from `txid`).
pub fn user_op_id(op: &UserOperation) -> [u8; 32] {
    user_op_hash(op)
}

/// Pure admission gate: activation, codec/bounds, fee floor and paymaster
/// solvency before inclusion (candidate invariant #33).
pub fn validate_admission(
    op: &UserOperation,
    ctx: &UserOpAdmission,
) -> Result<(), UserOpAdmissionError> {
    if !ctx.active {
        return Err(UserOpAdmissionError::NotActive);
    }
    validate_user_op_admission(op, ctx.base_fee, ctx.fee_active, ctx.deposit)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aa::{UserGasLimits, USER_OP_FORMAT_VERSION};

    fn op() -> UserOperation {
        UserOperation {
            sender: "sc1sender".to_string(),
            nonce: 1,
            init_code: Vec::new(),
            call_data: vec![1],
            gas_limits: UserGasLimits {
                validation: 1000,
                execution: 21_000,
            },
            max_fee_per_gas: 100,
            max_priority_fee_per_gas: 10,
            paymaster_and_data: Vec::new(),
            signature: vec![0; 64],
        }
    }

    #[test]
    fn admission_is_gated_by_activation_and_solvency() {
        let active = UserOpAdmission {
            base_fee: 1,
            fee_active: true,
            deposit: 0,
            active: true,
        };
        assert!(validate_admission(&op(), &active).is_ok());
        assert_eq!(
            validate_admission(
                &op(),
                &UserOpAdmission {
                    active: false,
                    ..active
                }
            ),
            Err(UserOpAdmissionError::NotActive)
        );
        let mut sponsored = op();
        sponsored.paymaster_and_data = vec![1];
        assert!(matches!(
            validate_admission(&sponsored, &active),
            Err(UserOpAdmissionError::Invalid(_))
        ));
        assert!(validate_admission(
            &sponsored,
            &UserOpAdmission {
                deposit: 22_000,
                ..active
            }
        )
        .is_ok());
        assert_eq!(USER_OP_FORMAT_VERSION, 1);
    }
}
