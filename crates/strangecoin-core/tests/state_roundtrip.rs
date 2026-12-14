use strangecoin_core::consensus::CHAIN_ID_REGTEST;
use strangecoin_core::state::{apply_block, unapply_block, State};
use strangecoin_core::types::{Block, Transaction};

use proptest::prelude::*;

fn make_state(balances: Vec<(String, u64)>) -> State {
    let mut state = State::new();
    for (addr, bal) in balances {
        state.set_balance(&addr, bal);
    }
    state
}

fn genesis_block(txs: Vec<Transaction>) -> Block {
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index: 0,
        timestamp: 0,
        transactions: txs,
        previous_hash: String::new(),
        hash: "genesis_hash".to_string(),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

fn transfer_block(index: u64, txs: Vec<Transaction>) -> Block {
    let mut all_txs = vec![coinbase("miner", 0)];
    all_txs.extend(txs);
    Block {
        scip_signals: 0,
        base_fee_per_gas: 0,
        index,
        timestamp: index * 600,
        transactions: all_txs,
        previous_hash: format!("prev_{}", index - 1),
        hash: format!("hash_{}", index),
        nonce: 0,
        target: "ff".to_string(),
        consensus_version: 1,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    }
}

fn coinbase(receiver: &str, amount: u64) -> Transaction {
    Transaction::coinbase("coinbase", receiver, amount, 3)
}

fn transfer(sender: &str, receiver: &str, amount: u64, nonce: u64) -> Transaction {
    Transaction::transfer(sender, receiver, amount, nonce, 3)
}

proptest! {
    #[test]
    fn apply_unapply_roundtrip_single_tx(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
    ) {
        let state = make_state(vec![
            ("alice".to_string(), sender_bal),
            ("bob".to_string(), 0),
        ]);
        state.clone().set_nonce("alice", 0);

        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let txs = vec![transfer("alice", "bob", amount, 1)];
        let block = transfer_block(1, txs);
        let after_block = apply_block(&after_genesis, &block, CHAIN_ID_REGTEST).unwrap();

        let restored = unapply_block(&after_block, &block, CHAIN_ID_REGTEST).unwrap();
        prop_assert_eq!(restored, after_genesis);
    }

    #[test]
    fn apply_unapply_roundtrip_multiple_blocks(
        bal1 in 5000u64..100_000u64,
        bal2 in 5000u64..100_000u64,
        amt1 in 100u64..2000u64,
        amt2 in 100u64..2000u64,
        amt3 in 100u64..2000u64,
    ) {
        let mut state = State::new();
        state.set_balance("alice", bal1);
        state.set_balance("bob", bal2);
        state.set_nonce("alice", 0);
        state.set_nonce("bob", 0);

        let genesis = genesis_block(vec![
            coinbase("alice", bal1),
            coinbase("bob", bal2),
        ]);
        let s0 = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let txs1 = vec![transfer("alice", "bob", amt1, 1)];
        let b1 = transfer_block(1, txs1);
        let s1 = apply_block(&s0, &b1, CHAIN_ID_REGTEST).unwrap();

        let txs2 = vec![transfer("bob", "alice", amt2, 1)];
        let b2 = transfer_block(2, txs2);
        let s2 = apply_block(&s1, &b2, CHAIN_ID_REGTEST).unwrap();

        let txs3 = vec![transfer("alice", "bob", amt3.min(s2.get_balance("alice")), 2)];
        let b3 = transfer_block(3, txs3);

        if let Ok(s3) = apply_block(&s2, &b3, CHAIN_ID_REGTEST) {
            let r2 = unapply_block(&s3, &b3, CHAIN_ID_REGTEST).unwrap();
            prop_assert_eq!(&r2, &s2);
            let r1 = unapply_block(&r2, &b2, CHAIN_ID_REGTEST).unwrap();
            prop_assert_eq!(&r1, &s1);
            let r0 = unapply_block(&r1, &b1, CHAIN_ID_REGTEST).unwrap();
            prop_assert_eq!(&r0, &s0);
        }
    }

    #[test]
    fn apply_preserves_total_supply(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
    ) {
        let state = make_state(vec![("alice".to_string(), sender_bal)]);
        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();
        let supply_before = after_genesis.total_supply();

        let txs = vec![transfer("alice", "bob", amount, 1)];
        let block = transfer_block(1, txs);
        let after_block = apply_block(&after_genesis, &block, CHAIN_ID_REGTEST).unwrap();

        prop_assert_eq!(after_block.total_supply(), supply_before);
    }

    #[test]
    fn unapply_restores_state_exactly(
        sender_bal in 1000u64..1_000_000u64,
        amount in 1u64..500u64,
    ) {
        let mut state = State::new();
        state.set_balance("alice", sender_bal);
        state.set_nonce("alice", 0);

        let genesis = genesis_block(vec![coinbase("alice", sender_bal)]);
        let after_genesis = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let txs = vec![transfer("alice", "bob", amount, 1)];
        let block = transfer_block(1, txs);
        let after_block = apply_block(&after_genesis, &block, CHAIN_ID_REGTEST).unwrap();

        let restored = unapply_block(&after_block, &block, CHAIN_ID_REGTEST).unwrap();
        prop_assert_eq!(restored.get_balance("alice"), after_genesis.get_balance("alice"));
        prop_assert_eq!(restored.get_balance("bob"), after_genesis.get_balance("bob"));
        prop_assert_eq!(restored.get_nonce("alice"), after_genesis.get_nonce("alice"));
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn genesis_creates_value() {
        let state = State::new();
        let block = genesis_block(vec![coinbase("miner", 100_000)]);
        let new_state = apply_block(&state, &block, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(new_state.get_balance("miner"), 100_000);
        assert_eq!(new_state.total_supply(), 100_000);
    }

    #[test]
    fn unapply_genesis_removes_value() {
        let state = State::new();
        let block = genesis_block(vec![coinbase("miner", 100_000)]);
        let applied = apply_block(&state, &block, CHAIN_ID_REGTEST).unwrap();
        let restored = unapply_block(&applied, &block, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(restored, state);
    }

    #[test]
    fn chain_of_blocks_roundtrip() {
        let state = State::new();

        let genesis = genesis_block(vec![coinbase("alice", 10_000), coinbase("bob", 5_000)]);
        let s0 = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let b1 = transfer_block(1, vec![transfer("alice", "bob", 1000, 1)]);
        let s1 = apply_block(&s0, &b1, CHAIN_ID_REGTEST).unwrap();

        let b2 = transfer_block(2, vec![transfer("bob", "alice", 500, 1)]);
        let s2 = apply_block(&s1, &b2, CHAIN_ID_REGTEST).unwrap();

        let b3 = transfer_block(3, vec![transfer("alice", "bob", 2000, 2)]);
        let s3 = apply_block(&s2, &b3, CHAIN_ID_REGTEST).unwrap();

        assert_eq!(s3.get_balance("alice"), 7500);
        assert_eq!(s3.get_balance("bob"), 7500);
        assert_eq!(s3.total_supply(), 15_000);

        let r3 = unapply_block(&s3, &b3, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r3, s2);
        let r2 = unapply_block(&r3, &b2, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r2, s1);
        let r1 = unapply_block(&r2, &b1, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r1, s0);
        let r0 = unapply_block(&r1, &genesis, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r0, state);
    }

    #[test]
    fn nonce_tracking() {
        let mut state = State::new();
        state.set_balance("alice", 10_000);
        state.set_nonce("alice", 0);

        let genesis = genesis_block(vec![coinbase("alice", 10_000)]);
        let s0 = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let b1 = transfer_block(1, vec![transfer("alice", "bob", 100, 1)]);
        let s1 = apply_block(&s0, &b1, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(s1.get_nonce("alice"), 1);

        let b2 = transfer_block(2, vec![transfer("alice", "bob", 100, 2)]);
        let s2 = apply_block(&s1, &b2, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(s2.get_nonce("alice"), 2);

        let r2 = unapply_block(&s2, &b2, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r2.get_nonce("alice"), 1);
        let r1 = unapply_block(&r2, &b1, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(r1.get_nonce("alice"), 0);
    }

    #[test]
    fn insufficient_balance_rejected() {
        let state = make_state(vec![("alice".to_string(), 100)]);
        let block = transfer_block(1, vec![transfer("alice", "bob", 200, 1)]);
        assert!(apply_block(&state, &block, CHAIN_ID_REGTEST).is_err());
    }

    #[test]
    fn zero_amount_transfer() {
        let state = State::new();

        let genesis = genesis_block(vec![coinbase("alice", 1000)]);
        let s0 = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let block = transfer_block(1, vec![transfer("alice", "bob", 0, 1)]);
        let s1 = apply_block(&s0, &block, CHAIN_ID_REGTEST).unwrap();

        assert_eq!(s1.get_balance("alice"), 1000);
        assert_eq!(s1.get_balance("bob"), 0);
    }

    #[test]
    fn self_transfer() {
        let state = State::new();

        let genesis = genesis_block(vec![coinbase("alice", 1000)]);
        let s0 = apply_block(&state, &genesis, CHAIN_ID_REGTEST).unwrap();

        let block = transfer_block(1, vec![transfer("alice", "alice", 500, 1)]);
        let s1 = apply_block(&s0, &block, CHAIN_ID_REGTEST).unwrap();

        assert_eq!(s1.get_balance("alice"), 1000);
    }

    struct SuccessVm;

    impl strangecoin_core::VmExecutor for SuccessVm {
        type Error = strangecoin_core::VmError;

        fn execute(
            &self,
            ctx: strangecoin_core::ExecutionContext,
        ) -> Result<strangecoin_core::ExecutionResult, Self::Error> {
            // S1.5-FBP05: the real executor settles the top-level value
            // on entry and reports it in the audit trail; the mock mirrors
            // that so `apply_call` commits the move.
            let value_transfers = (ctx.value > 0)
                .then(|| strangecoin_core::ValueTransfer {
                    from: ctx.caller.clone(),
                    to: ctx.callee.clone(),
                    amount: ctx.value,
                })
                .into_iter()
                .collect::<Vec<_>>();
            Ok(strangecoin_core::ExecutionResult {
                gas_used: 42,
                logs: vec![],
                status: strangecoin_core::TxStatus::Success,
                return_data: vec![],
                storage_overlay: std::collections::HashMap::new(),
                value_transfers,
            })
        }

        fn gas_cost(&self, _opcode: strangecoin_core::Opcode) -> u64 {
            1
        }

        /// Deploy frames keep the FBP04 convention: the endowment is
        /// applied by `apply_create`, not reported as a VM transfer
        /// (S1.5-FBP05).
        fn execute_constructor(
            &self,
            _ctx: strangecoin_core::ExecutionContext,
        ) -> Result<strangecoin_core::ExecutionResult, Self::Error> {
            Ok(strangecoin_core::ExecutionResult {
                gas_used: 0,
                logs: Vec::new(),
                status: strangecoin_core::TxStatus::Success,
                return_data: Vec::new(),
                storage_overlay: std::collections::HashMap::new(),
                value_transfers: Vec::new(),
            })
        }

        fn register_code(
            &mut self,
            _address: &str,
            _wasm: Vec<u8>,
        ) -> Result<(), strangecoin_core::VmError> {
            Ok(())
        }
    }

    #[test]
    fn create_call_apply_unapply_roundtrip() {
        use strangecoin_core::state::apply_block_with_vm;

        let state = make_state(vec![("alice".to_string(), 5_000)]);
        let create = Transaction::create("alice", vec![0x00, 0x61, 0x73, 0x6d], vec![], 100, 0, 3);
        let contract = strangecoin_core::address::derive_contract_address("alice", 0, 3).unwrap();
        let call = Transaction::call("alice", &contract, vec![1], 10, 50_000, 1, 3);
        let block = transfer_block(1, vec![create, call]);

        let mut vm = SuccessVm;
        let applied = apply_block_with_vm(&state, &block, CHAIN_ID_REGTEST, &mut vm).unwrap();
        assert_eq!(applied.get_balance("alice"), 4_890);
        assert_eq!(applied.get_balance(&contract), 110);
        assert_eq!(applied.receipts.len(), 3);
        assert_eq!(applied.receipts[2].gas_used, 42);

        let restored = unapply_block(&applied, &block, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(restored, state);
        assert!(restored.get_account(&contract).is_none());
        assert!(restored.receipts.is_empty());
    }

    #[test]
    fn failed_call_roundtrip_does_not_move_value() {
        use strangecoin_core::state::apply_block_with_vm;

        struct FailVm;
        impl strangecoin_core::VmExecutor for FailVm {
            type Error = strangecoin_core::VmError;

            fn execute(
                &self,
                _ctx: strangecoin_core::ExecutionContext,
            ) -> Result<strangecoin_core::ExecutionResult, Self::Error> {
                Err(strangecoin_core::VmError::OutOfGas)
            }

            /// Deploy still succeeds (S1.5-FBP04): only `Call` frames fail —
            /// the scenario needs an installed contract whose call errors.
            fn execute_constructor(
                &self,
                _ctx: strangecoin_core::ExecutionContext,
            ) -> Result<strangecoin_core::ExecutionResult, Self::Error> {
                Ok(strangecoin_core::ExecutionResult {
                    gas_used: 0,
                    logs: Vec::new(),
                    status: strangecoin_core::TxStatus::Success,
                    return_data: Vec::new(),
                    storage_overlay: std::collections::HashMap::new(),
                    value_transfers: Vec::new(),
                })
            }

            fn gas_cost(&self, _opcode: strangecoin_core::Opcode) -> u64 {
                1
            }

            fn register_code(
                &mut self,
                _address: &str,
                _wasm: Vec<u8>,
            ) -> Result<(), strangecoin_core::VmError> {
                Ok(())
            }
        }

        let state = make_state(vec![("alice".to_string(), 5_000)]);
        let create = Transaction::create("alice", vec![0x00, 0x61, 0x73, 0x6d], vec![], 100, 0, 3);
        let contract = strangecoin_core::address::derive_contract_address("alice", 0, 3).unwrap();
        let call = Transaction::call("alice", &contract, vec![], 10, 50_000, 1, 3);
        let block = transfer_block(1, vec![create, call]);

        let mut vm = FailVm;
        let applied = apply_block_with_vm(&state, &block, CHAIN_ID_REGTEST, &mut vm).unwrap();
        assert_eq!(
            applied.receipts[2].status,
            strangecoin_core::TxStatus::OutOfGas
        );
        assert_eq!(applied.get_balance("alice"), 4_900);
        assert_eq!(
            applied.get_balance(&contract),
            100,
            "value stays on failure"
        );

        let restored = unapply_block(&applied, &block, CHAIN_ID_REGTEST).unwrap();
        assert_eq!(restored, state);
    }
}
