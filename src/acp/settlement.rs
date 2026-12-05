//! `RealEscrowVault` (AI-P08, ADR-0030 Amendment A): production
//! `EscrowSettlement` + `AcpTimeoutRefund` over `BlockchainFacade`.
//!
//! Agent signatures stay in the calldata; the node only supplies a
//! deterministic *relayer* secp256k1 subkey derived from its long-term seed
//! under the `escrow_submitter_v1` domain (no agent key, no operator wallet
//! key, no config secret — invariant #26). After `apply_tx` the block is
//! mined and the receipt status is checked: a reverted contract call is a
//! fail-closed error, never a silent "settled" state.

use std::sync::Arc;

use secp256k1::{PublicKey, Secp256k1, SecretKey};
use strangecoin_core::address::encode_address;
use strangecoin_core::escrow;
use strangecoin_core::serialize::txid;
use strangecoin_core::types::Transaction;
use strangecoin_core::vm::TxStatus;
use strangecoin_net::{AcpTimeoutRefund, EscrowAction, EscrowSettlement, LifecycleRecord};

use crate::BlockchainFacade;

/// Deterministic relayer key from the node seed (AI-P06 `agent_subkey_v1`
/// pattern). Retries the counter only for the astronomically rare case of an
/// invalid scalar; no RNG and no wall clock.
pub fn derive_submitter_key(node_seed: &[u8; 32]) -> SecretKey {
    let secp = Secp256k1::new();
    let mut counter = 0u32;
    loop {
        let mut hasher = blake3::Hasher::new();
        hasher.update(node_seed);
        hasher.update(b"escrow_submitter_v1");
        hasher.update(&counter.to_le_bytes());
        let digest = hasher.finalize();
        if let Ok(sk) = SecretKey::from_slice(digest.as_bytes()) {
            let _ = PublicKey::from_secret_key(&secp, &sk);
            return sk;
        }
        counter = counter.wrapping_add(1);
    }
}

/// Production fallback when no `EscrowVault` is configured. It is not the
/// test mock (`NoopEscrowVault`): every call is a typed configuration
/// error, and escrow-referencing messages already fail earlier in the
/// handler's `NotConfigured` guard.
pub struct UnconfiguredEscrowVault;

impl EscrowSettlement for UnconfiguredEscrowVault {
    fn release(&self, _action: &EscrowAction) -> Result<(), String> {
        Err("[acp] escrow_contract is not configured".to_string())
    }

    fn refund(&self, _action: &EscrowAction) -> Result<(), String> {
        Err("[acp] escrow_contract is not configured".to_string())
    }
}

impl AcpTimeoutRefund for UnconfiguredEscrowVault {
    fn refund_timeout(&self, _record: &LifecycleRecord) -> Result<(), String> {
        Err("[acp] escrow_contract is not configured".to_string())
    }
}

/// Production settlement adapter. Constructed only when `[acp]
/// escrow_contract` is configured; otherwise the node never handles escrow
/// ACP messages at all.
pub struct RealEscrowVault {
    blockchain: Arc<BlockchainFacade>,
    vault: String,
    submitter: String,
    submitter_sk: SecretKey,
    chain_id: u32,
}

impl RealEscrowVault {
    pub fn new(
        blockchain: Arc<BlockchainFacade>,
        vault: String,
        chain_id: u32,
        node_seed: [u8; 32],
    ) -> Self {
        let submitter_sk = derive_submitter_key(&node_seed);
        let submitter = encode_address(
            &PublicKey::from_secret_key(&Secp256k1::new(), &submitter_sk),
            chain_id,
        )
        .expect("relayer address must encode on the node's network");
        Self {
            blockchain,
            vault,
            submitter,
            submitter_sk,
            chain_id,
        }
    }

    /// Address that pays gas for release/refund calls (observability).
    pub fn submitter(&self) -> &str {
        &self.submitter
    }

    fn submit(&self, data: Vec<u8>) -> Result<(), String> {
        let nonce = self.blockchain.get_nonce(&self.submitter) + 1;
        let mut tx = Transaction::call(
            &self.submitter,
            &self.vault,
            data,
            0,
            300_000,
            nonce,
            self.chain_id,
        );
        crate::test_support::sign_transaction(&mut tx, &self.submitter_sk);
        let id = txid(&tx);
        self.blockchain
            .apply_tx(tx)
            .map_err(|err| format!("escrow tx rejected: {err}"))?;
        let (progress_tx, _progress_rx) = std::sync::mpsc::channel();
        let shutdown = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if self.blockchain.mine_block(progress_tx, &shutdown).is_none() {
            return Err("escrow settlement block could not be mined".to_string());
        }
        match self
            .blockchain
            .tip_receipts()
            .iter()
            .find(|receipt| receipt.txid == id)
        {
            Some(receipt) if receipt.status == TxStatus::Success => Ok(()),
            Some(receipt) => Err(format!(
                "escrow tx reverted on-chain: status={:?}, gas_used={}",
                receipt.status, receipt.gas_used
            )),
            None => Err("escrow tx missing from the mined tip".to_string()),
        }
    }
}

impl EscrowSettlement for RealEscrowVault {
    fn release(&self, action: &EscrowAction) -> Result<(), String> {
        let EscrowAction::Release {
            id_bytes,
            signature_a,
            signature_b,
            ..
        } = action
        else {
            return Err("release adapter got a refund action".to_string());
        };
        self.submit(escrow::encode_release(id_bytes, signature_a, signature_b))
    }

    fn refund(&self, action: &EscrowAction) -> Result<(), String> {
        let EscrowAction::Refund {
            id_bytes,
            signature_a,
            signature_b,
            ..
        } = action
        else {
            return Err("refund adapter got a release action".to_string());
        };
        self.submit(escrow::encode_refund(
            id_bytes,
            signature_a,
            signature_b.as_ref(),
        ))
    }
}

impl AcpTimeoutRefund for RealEscrowVault {
    fn refund_timeout(&self, record: &LifecycleRecord) -> Result<(), String> {
        let id_bytes = record
            .id_bytes
            .ok_or_else(|| "timed-out task has no escrow id".to_string())?;
        if record.escrow_txid.is_none() {
            return Err("timed-out task has no escrow txid".to_string());
        }
        self.submit(escrow::encode_refund_timeout(&id_bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submitter_key_is_deterministic_and_seed_bound() {
        let a = derive_submitter_key(&[0x11; 32]);
        let b = derive_submitter_key(&[0x11; 32]);
        let c = derive_submitter_key(&[0x12; 32]);
        assert_eq!(a.secret_bytes(), b.secret_bytes());
        assert_ne!(a.secret_bytes(), c.secret_bytes());
    }
}
