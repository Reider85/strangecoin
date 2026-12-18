//! Bundler role (S5-core-P05, ADR-0041 §5) — opt-in, config-gated.
//!
//! The bundler assembles queued UserOperations into one canonical bundle call
//! to the EntryPoint precompile `0x08`. It never fabricates fees or gas: the
//! fee cap/tip and the gas limit are derived from the admitted operations and
//! the committed tip's base fee. A signing key is required — without one the
//! bundler stays idle and logs honestly (no unsigned system transaction).

use secp256k1::{Message, PublicKey, Secp256k1, SecretKey};
use strangecoin_core::aa::{encode_bundle, UserOperation, ENTRY_POINT_BASE_GAS};
use strangecoin_core::types::{CallTx, Transaction};
use strangecoin_core::vm::BLOCK_GAS_LIMIT;

pub const BUNDLE_MAX_OPS: usize = 32;
pub const ENTRY_POINT_ADDRESS: &str = "0x08";

/// A bundle ready for block assembly, plus the pooled ids to remove on commit.
#[derive(Clone, Debug)]
pub struct BundlePlan {
    pub transaction: Transaction,
    pub ids: Vec<[u8; 32]>,
}

/// Build and sign one EntryPoint bundle transaction. `nonce` and `base_fee`
/// come from committed chain state; no wall clock or RNG is involved.
pub fn plan_bundle(
    ops: Vec<UserOperation>,
    chain_id: u32,
    nonce: u64,
    base_fee: u64,
    key: &SecretKey,
) -> Option<BundlePlan> {
    if ops.is_empty() || ops.len() > BUNDLE_MAX_OPS {
        return None;
    }
    let ids = ops.iter().map(|op| op.hash()).collect();
    let data = encode_bundle(&ops).ok()?;
    let declared: u64 = ops.iter().map(|op| op.gas_limits.total()).sum();
    let gas_limit = declared.saturating_add(ENTRY_POINT_BASE_GAS);
    if gas_limit > BLOCK_GAS_LIMIT {
        return None;
    }
    let secp = Secp256k1::new();
    let public = PublicKey::from_secret_key(&secp, key);
    let from = crate::address::encode_address(&public, chain_id).ok()?;
    let tip = ops
        .iter()
        .map(|op| op.max_priority_fee_per_gas)
        .min()
        .unwrap_or(1)
        .max(1);
    let mut transaction = Transaction::Call(CallTx {
        from,
        to: ENTRY_POINT_ADDRESS.to_string(),
        data,
        value: 0,
        gas_limit,
        max_fee_per_gas: base_fee.saturating_add(tip),
        max_priority_fee_per_gas: tip,
        nonce,
        chain_id,
        signature: Vec::new(),
    });
    let digest = blake3::hash(&strangecoin_core::serialize::serialize_transaction(
        &transaction,
    ));
    let msg = Message::from_digest_slice(digest.as_bytes()).ok()?;
    let sig: secp256k1::ecdsa::RecoverableSignature = secp.sign_ecdsa_recoverable(&msg, key);
    let (rec_id, compact) = sig.serialize_compact();
    let mut signature = compact.to_vec();
    signature.push(rec_id.to_i32() as u8);
    *transaction.signature_mut() = signature;
    Some(BundlePlan { transaction, ids })
}

#[cfg(test)]
mod tests {
    use super::*;
    use strangecoin_core::aa::UserGasLimits;
    use strangecoin_core::consensus::CHAIN_ID_REGTEST;

    fn op(nonce: u64) -> UserOperation {
        UserOperation {
            sender: "sc1account".to_string(),
            nonce,
            init_code: Vec::new(),
            call_data: Vec::new(),
            gas_limits: UserGasLimits {
                validation: 1_000,
                execution: 21_000,
            },
            max_fee_per_gas: 100,
            max_priority_fee_per_gas: 10,
            paymaster_and_data: Vec::new(),
            signature: vec![0; 64],
        }
    }

    #[test]
    fn bundle_is_signed_deterministically_and_bounded() {
        let key = SecretKey::from_slice(&[0x11; 32]).unwrap();
        let first = plan_bundle(vec![op(1)], CHAIN_ID_REGTEST, 0, 1, &key).unwrap();
        let second = plan_bundle(vec![op(1)], CHAIN_ID_REGTEST, 0, 1, &key).unwrap();
        assert_eq!(first.transaction, second.transaction);
        assert!(strangecoin_core::consensus::verify_transaction(&first.transaction).is_ok());
        assert_eq!(first.ids.len(), 1);
        assert!(plan_bundle(Vec::new(), CHAIN_ID_REGTEST, 0, 1, &key).is_none());
    }
}
