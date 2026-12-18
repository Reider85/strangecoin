//! EntryPoint precompile `0x08` (S5-core-P05, ADR-0041, SCIP-0006).
//!
//! Pure part: decode a canonical UserOperation bundle, enforce the structural
//! gas bounds (bounded `validateUserOp`, block gas limit, operation caps) and
//! return one commitment per operation. Delegated signature validation itself
//! is context-aware and lives in `WasmiExecutor::execute_precompile`: it needs
//! the account code registry and a read-only, gas-capped child frame.

use strangecoin_core::aa::{
    decode_bundle, user_op_hash, UserOperation, ENTRY_POINT_BASE_GAS, VALIDATE_USER_OP_GAS_LIMIT,
};
use strangecoin_core::vm::BLOCK_GAS_LIMIT;

use super::{PrecompileError, PrecompileOutput};

/// Structural checks of one operation that need no chain state.
pub fn validate_structure(op: &UserOperation) -> Result<(), PrecompileError> {
    if op.gas_limits.validation > VALIDATE_USER_OP_GAS_LIMIT {
        return Err(PrecompileError::invalid_input(format!(
            "validateUserOp gas {} exceeds cap {}",
            op.gas_limits.validation, VALIDATE_USER_OP_GAS_LIMIT
        )));
    }
    if op.gas_limits.total() > BLOCK_GAS_LIMIT {
        return Err(PrecompileError::invalid_input(format!(
            "UserOperation gas {} exceeds block limit {}",
            op.gas_limits.total(),
            BLOCK_GAS_LIMIT
        )));
    }
    if op.max_priority_fee_per_gas > op.max_fee_per_gas {
        return Err(PrecompileError::invalid_input(
            "priority fee exceeds max fee",
        ));
    }
    Ok(())
}

/// Pure EntryPoint run: output = concatenated `user_op_hash` commitments,
/// gas = base + sum of declared operation gas (deterministic upper bound).
pub fn run(data: &[u8]) -> Result<PrecompileOutput, PrecompileError> {
    let ops = decode_bundle(data).map_err(|err| {
        PrecompileError::invalid_input(format!("bad UserOperation bundle: {err}"))
    })?;
    let mut gas = ENTRY_POINT_BASE_GAS as u128;
    let mut output = Vec::with_capacity(ops.len() * 32);
    for op in &ops {
        validate_structure(op)?;
        gas = gas.saturating_add(op.gas_limits.total() as u128);
        if gas > BLOCK_GAS_LIMIT as u128 {
            return Err(PrecompileError::invalid_input(
                "bundle gas exceeds block limit",
            ));
        }
        output.extend_from_slice(&user_op_hash(op));
    }
    Ok(PrecompileOutput {
        output,
        gas_used: gas as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::aa::{encode_bundle, UserGasLimits};

    fn op(validation: u64) -> UserOperation {
        UserOperation {
            sender: "sc1account".to_string(),
            nonce: 1,
            init_code: Vec::new(),
            call_data: Vec::new(),
            gas_limits: UserGasLimits {
                validation,
                execution: 21_000,
            },
            max_fee_per_gas: 100,
            max_priority_fee_per_gas: 10,
            paymaster_and_data: Vec::new(),
            signature: Vec::new(),
        }
    }

    #[test]
    fn entry_point_is_deterministic_and_bounded() {
        let data = encode_bundle(&[op(1_000)]).unwrap();
        let first = run(&data).unwrap();
        assert_eq!(first, run(&data).unwrap());
        assert_eq!(first.output.len(), 32);
        assert!(first.gas_used >= ENTRY_POINT_BASE_GAS);
        assert!(run(&encode_bundle(&[op(VALIDATE_USER_OP_GAS_LIMIT + 1)]).unwrap()).is_err());
        assert!(run(b"garbage").is_err());
    }
}
