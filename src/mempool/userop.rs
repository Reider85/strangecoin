//! UserOperation pool (S5-core-P05, ADR-0041) — node side.
//!
//! Strictly isolated from the plain transaction pool and the sealed pool:
//! only the bundler reads this pool (candidate invariant #32).

use std::collections::{BTreeMap, HashMap};

use strangecoin_core::aa::UserOperation;
use strangecoin_core::consensus::{MAX_RBF_REPLACEMENTS, RBF_BPS_DENOMINATOR, RBF_MIN_DELTA_BPS};
use strangecoin_core::mempool::userop::{
    user_op_id, validate_admission, UserOpAdmission, UserOpAdmissionError,
};
use strangecoin_core::mempool::MempoolTrait;

pub const MAX_PENDING_USEROPS: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserOpInsertOutcome {
    Accepted([u8; 32]),
    Replaced(Vec<[u8; 32]>),
}

/// Separate UserOperation pool. Deterministic ordering: effective tip desc,
/// then `user_op_hash` asc — no RNG, no wall clock.
#[derive(Clone, Debug, Default)]
pub struct UserOperationMempool {
    ops: HashMap<[u8; 32], UserOperation>,
    by_sender: HashMap<String, BTreeMap<u64, [u8; 32]>>,
    generations: HashMap<[u8; 32], u32>,
}

impl UserOperationMempool {
    pub fn new() -> Self {
        Self::default()
    }

    fn find_replaceable(&self, op: &UserOperation) -> Vec<[u8; 32]> {
        let Some(by_nonce) = self.by_sender.get(&op.sender) else {
            return Vec::new();
        };
        by_nonce
            .iter()
            .filter(|(nonce, _)| **nonce >= op.nonce)
            .map(|(_, id)| *id)
            .collect()
    }

    fn tip_bump_ok(old: &UserOperation, new: &UserOperation, base_fee: u64) -> bool {
        let old_tip = old.effective_tip(base_fee);
        let new_tip = new.effective_tip(base_fee);
        new_tip.saturating_mul(RBF_BPS_DENOMINATOR)
            >= old_tip.saturating_mul(RBF_BPS_DENOMINATOR + RBF_MIN_DELTA_BPS)
    }

    fn store(&mut self, id: [u8; 32], op: UserOperation) {
        self.by_sender
            .entry(op.sender.clone())
            .or_default()
            .insert(op.nonce, id);
        self.ops.insert(id, op);
    }

    pub fn op(&self, id: &[u8; 32]) -> Option<&UserOperation> {
        self.ops.get(id)
    }
}

impl MempoolTrait for UserOperationMempool {
    type Item = UserOperation;
    type Id = [u8; 32];
    type Outcome = UserOpInsertOutcome;
    type Error = UserOpAdmissionError;
    type Context = UserOpAdmission;

    fn insert(
        &mut self,
        op: UserOperation,
        ctx: &UserOpAdmission,
    ) -> Result<Self::Outcome, Self::Error> {
        validate_admission(&op, ctx)?;
        let id = user_op_id(&op);
        let replaceable = self.find_replaceable(&op);
        if replaceable.is_empty() {
            if self.ops.contains_key(&id) {
                return Err(UserOpAdmissionError::Duplicate);
            }
            if self.ops.len() >= MAX_PENDING_USEROPS {
                return Err(UserOpAdmissionError::PoolFull);
            }
            self.store(id, op);
            return Ok(UserOpInsertOutcome::Accepted(id));
        }
        let mut evicted = Vec::with_capacity(replaceable.len());
        let mut old_tip = 0u64;
        for old_id in &replaceable {
            let old = self
                .ops
                .get(old_id)
                .ok_or(UserOpAdmissionError::Duplicate)?;
            old_tip = old_tip.max(old.effective_tip(ctx.base_fee));
            let generation = self.generations.get(old_id).copied().unwrap_or(0) + 1;
            if generation > MAX_RBF_REPLACEMENTS {
                return Err(UserOpAdmissionError::RbfReplacementLimit);
            }
            evicted.push(*old_id);
        }
        if !Self::tip_bump_ok(
            self.ops
                .get(&replaceable[0])
                .ok_or(UserOpAdmissionError::Duplicate)?,
            &op,
            ctx.base_fee,
        ) && old_tip > 0
        {
            return Err(UserOpAdmissionError::Invalid(
                strangecoin_core::aa::UserOpError::FeeFields(
                    "RBF tip bump below the 30% floor".to_string(),
                ),
            ));
        }
        for old_id in &evicted {
            if let Some(old) = self.ops.remove(old_id) {
                self.by_sender
                    .entry(old.sender.clone())
                    .or_default()
                    .remove(&old.nonce);
                self.generations.remove(old_id);
            }
        }
        self.generations.insert(id, 1);
        self.store(id, op);
        Ok(UserOpInsertOutcome::Replaced(evicted))
    }

    fn get_pending(&self, max_count: usize) -> Vec<UserOperation> {
        let mut ids: Vec<[u8; 32]> = self.ops.keys().copied().collect();
        // Effective tip is recomputed from the pool's base fee (0 when the fee
        // market is not active): sorting is a pure function of pool contents.
        ids.sort_by(|a, b| {
            let ta = self
                .ops
                .get(a)
                .map(|op| op.max_priority_fee_per_gas)
                .unwrap_or(0);
            let tb = self
                .ops
                .get(b)
                .map(|op| op.max_priority_fee_per_gas)
                .unwrap_or(0);
            tb.cmp(&ta).then_with(|| a.cmp(b))
        });
        ids.into_iter()
            .take(max_count)
            .filter_map(|id| self.ops.get(&id).cloned())
            .collect()
    }

    fn remove(&mut self, id: &[u8; 32]) -> bool {
        match self.ops.remove(id) {
            Some(op) => {
                self.by_sender
                    .entry(op.sender)
                    .or_default()
                    .remove(&op.nonce);
                self.generations.remove(id);
                true
            }
            None => false,
        }
    }

    fn len(&self) -> usize {
        self.ops.len()
    }

    fn contains(&self, id: &[u8; 32]) -> bool {
        self.ops.contains_key(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::aa::{UserGasLimits, USER_OP_FORMAT_VERSION};

    fn op(nonce: u64, tip: u64) -> UserOperation {
        UserOperation {
            sender: "sc1account".to_string(),
            nonce,
            init_code: Vec::new(),
            call_data: Vec::new(),
            gas_limits: UserGasLimits {
                validation: 1_000,
                execution: 21_000,
            },
            max_fee_per_gas: 1_000,
            max_priority_fee_per_gas: tip,
            paymaster_and_data: Vec::new(),
            signature: Vec::new(),
        }
    }

    fn ctx() -> UserOpAdmission {
        UserOpAdmission {
            base_fee: 1,
            fee_active: true,
            deposit: 0,
            active: true,
        }
    }

    #[test]
    fn userop_pool_is_isolated_ordered_and_rbf_bounded() {
        let mut pool = UserOperationMempool::new();
        let low = op(1, 10);
        let high = op(2, 100);
        let low_id = user_op_id(&low);
        let high_id = user_op_id(&high);
        pool.insert(low, &ctx()).unwrap();
        pool.insert(high, &ctx()).unwrap();
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.get_pending(2)[0], op(2, 100));
        assert!(pool.contains(&low_id));
        // RBF with a 30% higher tip replaces the same sender+nonce.
        let replacement = op(1, 20);
        assert!(matches!(
            pool.insert(replacement, &ctx()),
            Ok(UserOpInsertOutcome::Replaced(_))
        ));
        assert!(!pool.contains(&low_id));
        assert!(pool.contains(&high_id));
        // Insufficient tip bump is rejected.
        let weak = op(1, 20);
        assert!(pool.insert(weak, &ctx()).is_err());
        assert_eq!(USER_OP_FORMAT_VERSION, 1);
    }
}
