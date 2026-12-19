//! Staking infrastructure placeholder (S5-core-P07, ADR-0042, SCIP-0007).
//!
//! Pure functions only: no I/O, no clock, no RNG, no floats. All stake math
//! uses `u128` intermediates with checked/saturating casts to the consensus
//! `u64` amounts. `SlashingCondition` is a Stage 7 type surface — no rule here
//! is active, and no rewards or lock-up exist in v1.
//!
//! `STAKING_CONSENSUS_VERSION` is the pre-mainnet allocation for SCIP-7 in
//! `STAGE5_SCIP_VERSIONS`. Core derives the gate from the hash-committed
//! `Block::consensus_version`; the node derives it from its P01 registry.

use crate::error::CoreError;
use crate::state::State;
use crate::types::{Account, Transaction};
use std::collections::HashMap;

/// SCIP-7 consensus version (ADR-0042 allocation).
pub const STAKING_CONSENSUS_VERSION: u32 = 6;

/// Atomic units per SC (same convention as `economics::emission`).
pub const SC_ATOMIC_UNITS: u64 = 100_000_000;

/// ARCHITECT §7.5: minimum stake 1000 SC.
pub const MIN_STAKE_ATOMIC: u64 = 1000 * SC_ATOMIC_UNITS;

/// ARCHITECT §7.5: one validator may hold at most 5% of total supply.
pub const MAX_STAKE_FRACTION_NUM: u64 = 5;
pub const MAX_STAKE_FRACTION_DEN: u64 = 100;

/// Reserved account namespace. Bech32 addresses never start with this prefix,
/// so a synthetic stake account cannot collide with a wallet address.
pub const STAKE_ACCOUNT_PREFIX: &str = "stake/";
pub const MAX_VALIDATOR_LEN: usize = 128;

/// A recorded validator deposit (validator address + atomic amount).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Deposit {
    pub validator: String,
    pub amount: u64,
}

/// Stage 7 type surface: a withdrawal intent. Free in v1 (no lock, no delay),
/// so `requested_height` is recorded but does not constrain the withdrawal.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WithdrawalIntent {
    pub validator: String,
    pub amount: u64,
    pub requested_height: u64,
}

/// Stage 7 type surface only — no slashing rule is active in v1 (ADR-0042).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlashingCondition {
    DoubleVote,
    SurroundVote,
    InactivityLeak,
}

/// Read-only validator-set seam implemented by `State` for RPC/indexer use.
pub trait ValidatorSet {
    fn deposit_of(&self, validator: &str) -> u64;
    fn validators(&self) -> Vec<Deposit>;
}

impl ValidatorSet for State {
    fn deposit_of(&self, validator: &str) -> u64 {
        deposit_of(&self.balances, validator)
    }

    fn validators(&self) -> Vec<Deposit> {
        validator_set(&self.balances)
    }
}

/// Domain-separated state key for a validator's stake account.
pub fn stake_account_key(validator: &str) -> String {
    format!("{STAKE_ACCOUNT_PREFIX}{validator}")
}

/// True for a synthetic staking account; ordinary transfers must never touch
/// these keys (enforced by the state transition, not here).
pub fn is_stake_account(key: &str) -> bool {
    key.starts_with(STAKE_ACCOUNT_PREFIX)
}

/// Structural validation of a validator identifier before any state mutation.
pub fn validate_validator(validator: &str) -> Result<(), CoreError> {
    if validator.is_empty() || validator.len() > MAX_VALIDATOR_LEN {
        return Err(CoreError::InvalidValidator {
            reason: format!(
                "validator length must be 1..={MAX_VALIDATOR_LEN}, got {}",
                validator.len()
            ),
        });
    }
    if is_stake_account(validator) || validator.contains('/') {
        return Err(CoreError::InvalidValidator {
            reason: "validator must be a plain address, not a reserved namespace".to_string(),
        });
    }
    Ok(())
}

/// Minimum and maximum (5% of supply) for a deposit, checked with `u128`.
/// `total_supply` is read from pre-deposit state so the rule is a pure function
/// of chain state, never of a clock or an operator override.
pub fn validate_deposit_amount(amount: u64, total_supply: u64) -> Result<(), CoreError> {
    if amount < MIN_STAKE_ATOMIC {
        return Err(CoreError::BelowMinStake {
            amount,
            minimum: MIN_STAKE_ATOMIC,
        });
    }
    let ceiling = (total_supply as u128) * (MAX_STAKE_FRACTION_NUM as u128)
        / (MAX_STAKE_FRACTION_DEN as u128);
    if (amount as u128) > ceiling {
        return Err(CoreError::AboveMaxStake {
            amount,
            maximum: ceiling.min(u64::MAX as u128) as u64,
        });
    }
    Ok(())
}

/// Exact, checked stake credit. The synthetic account balance grows by exactly
/// `amount`; total supply is unchanged because the payer is debited by the same
/// amount in the state transition.
pub fn apply_deposit(stake_balance: u64, amount: u64) -> Result<u64, CoreError> {
    stake_balance
        .checked_add(amount)
        .ok_or(CoreError::StateOverflow)
}

/// Free withdrawal in v1: no lock, no penalty, no reward. Exact inverse of
/// [`apply_deposit`]. `requested_height` is intentionally ignored (ADR-0042).
pub fn apply_withdrawal(stake_balance: u64, intent: &WithdrawalIntent) -> Result<u64, CoreError> {
    if intent.amount == 0 {
        return Err(CoreError::WithdrawalInvalid {
            reason: "withdrawal amount must be > 0".to_string(),
        });
    }
    stake_balance
        .checked_sub(intent.amount)
        .ok_or(CoreError::WithdrawalInvalid {
            reason: "withdrawal exceeds the recorded deposit".to_string(),
        })
}

/// Current stake of one validator (0 when no synthetic account is present).
pub fn deposit_of(balances: &HashMap<String, Account>, validator: &str) -> u64 {
    balances
        .get(&stake_account_key(validator))
        .map(|account| account.balance())
        .unwrap_or(0)
}

/// Full validator set, sorted by validator address for deterministic RPC and
/// state-root-independent reporting.
pub fn validator_set(balances: &HashMap<String, Account>) -> Vec<Deposit> {
    let mut entries: Vec<Deposit> = balances
        .iter()
        .filter(|(key, _)| is_stake_account(key))
        .map(|(key, account)| Deposit {
            validator: key[STAKE_ACCOUNT_PREFIX.len()..].to_string(),
            amount: account.balance(),
        })
        .filter(|entry| entry.amount > 0)
        .collect();
    entries.sort_by(|a, b| a.validator.cmp(&b.validator));
    entries
}

/// Validate a staking deposit transaction's static shape (before state apply).
pub fn validate_deposit_tx(tx: &Transaction, total_supply: u64) -> Result<(), CoreError> {
    let Transaction::ValidatorDeposit(deposit) = tx else {
        return Err(CoreError::UnsupportedTxType {
            reason: "not a validator deposit".to_string(),
        });
    };
    validate_validator(&deposit.validator)?;
    validate_deposit_amount(deposit.amount, total_supply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn balances(entries: &[(&str, u64)]) -> HashMap<String, Account> {
        entries
            .iter()
            .map(|(key, amount)| ((*key).to_string(), Account::eoa(*amount, 0)))
            .collect()
    }

    #[test]
    fn stake_key_is_domain_separated_and_reversible() {
        let key = stake_account_key("sc1validator");
        assert_eq!(key, "stake/sc1validator");
        assert!(is_stake_account(&key));
        assert!(!is_stake_account("sc1validator"));
    }

    #[test]
    fn deposit_bounds_are_fixed_point_and_deterministic() {
        assert!(validate_deposit_amount(MIN_STAKE_ATOMIC - 1, u64::MAX).is_err());
        assert!(validate_deposit_amount(MIN_STAKE_ATOMIC, u64::MAX).is_ok());
        let supply = 100 * MIN_STAKE_ATOMIC;
        assert!(validate_deposit_amount(6 * MIN_STAKE_ATOMIC, supply).is_err());
        assert!(validate_deposit_amount(5 * MIN_STAKE_ATOMIC, supply).is_ok());
        assert_eq!(
            validate_deposit_amount(5 * MIN_STAKE_ATOMIC, supply).is_ok(),
            validate_deposit_amount(5 * MIN_STAKE_ATOMIC, supply).is_ok()
        );
    }

    #[test]
    fn validator_shape_rejects_reserved_namespace() {
        assert!(validate_validator("").is_err());
        assert!(validate_validator(&"v".repeat(MAX_VALIDATOR_LEN + 1)).is_err());
        assert!(validate_validator("stake/sc1v").is_err());
        assert!(validate_validator("a/b").is_err());
        assert!(validate_validator("sc1v").is_ok());
    }

    #[test]
    fn deposit_and_withdrawal_are_exact_inverses() {
        let start = MIN_STAKE_ATOMIC;
        let after = apply_deposit(start, MIN_STAKE_ATOMIC).unwrap();
        assert_eq!(after, 2 * MIN_STAKE_ATOMIC);
        let intent = WithdrawalIntent {
            validator: "sc1v".to_string(),
            amount: MIN_STAKE_ATOMIC,
            requested_height: 0,
        };
        assert_eq!(apply_withdrawal(after, &intent).unwrap(), start);
        assert_eq!(apply_withdrawal(start, &intent).unwrap(), 0);
        assert!(apply_withdrawal(
            start,
            &WithdrawalIntent {
                amount: MIN_STAKE_ATOMIC + 1,
                ..intent.clone()
            }
        )
        .is_err());
        assert!(apply_withdrawal(
            start,
            &WithdrawalIntent {
                amount: 0,
                ..intent
            }
        )
        .is_err());
        assert!(apply_deposit(u64::MAX, 1).is_err());
    }

    #[test]
    fn validator_set_is_sorted_and_ignores_empty_accounts() {
        let state = balances(&[
            ("sc1normal", 500),
            ("stake/sc1b", 3 * MIN_STAKE_ATOMIC),
            ("stake/sc1a", 2 * MIN_STAKE_ATOMIC),
            ("stake/sc1empty", 0),
        ]);
        let set = validator_set(&state);
        assert_eq!(set.len(), 2);
        assert_eq!(set[0].validator, "sc1a");
        assert_eq!(set[1].validator, "sc1b");
        assert_eq!(deposit_of(&state, "sc1a"), 2 * MIN_STAKE_ATOMIC);
        assert_eq!(deposit_of(&state, "sc1missing"), 0);
    }
}
