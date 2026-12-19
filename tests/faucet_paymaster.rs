//! S5-core-P06: `faucet fund-paymaster` (ADR-0032) — calldata golden,
//! mainnet fail-closed and JSONL output against the hermetic mock ledger.

#![cfg(feature = "faucet")]

use std::path::PathBuf;

use strangecoin::devnet_core::{dev_account_address, DEVNET_ONLY_MNEMONIC};
use strangecoin::faucet::paymaster::{
    encode_paymaster_deposit_data, fund_paymaster, PaymasterFundingOptions,
    PAYMASTER_DEPOSIT_GAS_LIMIT,
};
use strangecoin::faucet::{
    config::validate_paymaster_address, FaucetConfig, FaucetError, HotWallet, Ledger,
};
use strangecoin::test_support::TestDir;
use strangecoin_core::aa::paymaster_deposit_selector;
use strangecoin_core::consensus::CHAIN_ID_MAINNET;
use strangecoin_core::serialize::deserialize_transaction_signed;
use strangecoin_core::Transaction;

fn test_config(dir: &TestDir, chain_id: u32) -> FaucetConfig {
    FaucetConfig {
        state_path: dir.path().join("state"),
        keystore_path: dir.path().join("hot.json"),
        chain_id,
        min_balance: 5_000,
        paymaster_address: "rsc1paymaster".into(),
        paymaster_deposit_amount: 1_000,
        ..Default::default()
    }
}

#[test]
fn deposit_calldata_golden_is_deterministic() {
    let agent = dev_account_address(0).unwrap();
    let data = encode_paymaster_deposit_data(&agent).unwrap();
    assert_eq!(data, encode_paymaster_deposit_data(&agent).unwrap());

    assert_eq!(&data[..4], &paymaster_deposit_selector());
    let addr_len = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    assert_eq!(addr_len, agent.len());
    assert!(addr_len > 0 && addr_len <= 80);
    assert_eq!(&data[8..8 + addr_len], agent.as_bytes());
    assert_eq!(
        data.len(),
        8 + addr_len + 33,
        "WAT requires 8 + addr_len + 33"
    );

    assert_eq!(
        hex::encode(&data),
        "54899d4f3f0000007273633171677a7868353538766773637676366a77307532757070726732777a396676783367736432346a7872666b37637567396b34647777796b6672306d02046bd287622186335273f8ae0423429c22a5868a20d556461a6dec7105b55ae7"
    );
}

#[test]
fn mainnet_config_is_rejected_before_any_deposit() {
    let dir = TestDir::new("faucet_paymaster_mainnet");
    let config = test_config(&dir, CHAIN_ID_MAINNET);
    assert!(matches!(
        config.validate(),
        Err(FaucetError::MainnetForbidden)
    ));

    let unknown = test_config(&dir, 99);
    assert!(unknown.validate().is_err());

    assert!(validate_paymaster_address("rsc1paymaster").is_ok());
    assert!(validate_paymaster_address("sc1paymaster").is_ok());
    assert!(validate_paymaster_address("tsc1paymaster").is_ok());
    assert!(validate_paymaster_address("0x08").is_ok());
    assert!(validate_paymaster_address("").is_err());
    assert!(validate_paymaster_address("not-an-address").is_err());
}

#[tokio::test]
async fn jsonl_record_and_signed_call_are_real() {
    let dir = TestDir::new("faucet_paymaster_jsonl");
    let config = test_config(&dir, 3);
    let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
    let ledger = Ledger::mock(3);
    ledger
        .as_mock()
        .unwrap()
        .set_balance(&wallet.address().unwrap(), 100_000);
    let agent = dev_account_address(1).unwrap();

    let record = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        agent: &agent,
        paymaster: &config.paymaster_address,
        amount: 1_000,
    })
    .await
    .unwrap();

    assert_eq!(record.agent, agent);
    assert_eq!(record.paymaster, "rsc1paymaster");
    assert_eq!(record.amount, 1_000);
    assert!(record.txid.starts_with("0x"));
    let json = serde_json::to_string(&record).unwrap();
    assert!(json.contains("\"agent\":"));
    assert!(json.contains("\"paymaster\":\"rsc1paymaster\""));
    assert!(json.contains("\"amount\":1000"));
    assert!(json.contains("\"txid\":\"0x"));

    let submitted = ledger.as_mock().unwrap().submitted();
    assert_eq!(submitted.len(), 1);
    let raw = hex::decode(submitted[0].strip_prefix("0x").unwrap()).unwrap();
    let tx = deserialize_transaction_signed(&raw).unwrap();
    let Transaction::Call(call) = tx else {
        panic!("paymaster deposit must be a Call, got {tx:?}");
    };
    assert_eq!(call.to, "rsc1paymaster");
    assert_eq!(
        call.value, 1_000,
        "the deposit is the call value (sc.value())"
    );
    assert_eq!(call.gas_limit, PAYMASTER_DEPOSIT_GAS_LIMIT);
    assert_eq!(call.data, encode_paymaster_deposit_data(&agent).unwrap());
}

#[tokio::test]
async fn chain_and_amount_guards_fail_closed_before_submit() {
    let dir = TestDir::new("faucet_paymaster_guards");
    let config = test_config(&dir, 3);
    let (wallet, _) = HotWallet::init(&config, "pass", DEVNET_ONLY_MNEMONIC).unwrap();
    let agent = dev_account_address(1).unwrap();

    let wrong_chain = Ledger::mock(1);
    wrong_chain
        .as_mock()
        .unwrap()
        .set_balance(&wallet.address().unwrap(), 100_000);
    let err = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &wrong_chain,
        agent: &agent,
        paymaster: &config.paymaster_address,
        amount: 1_000,
    })
    .await
    .unwrap_err();
    assert!(matches!(err, FaucetError::ChainMismatch { .. }));
    assert!(wrong_chain.as_mock().unwrap().submitted().is_empty());

    let ledger = Ledger::mock(3);
    ledger
        .as_mock()
        .unwrap()
        .set_balance(&wallet.address().unwrap(), 100_000);
    let err = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        agent: &agent,
        paymaster: &config.paymaster_address,
        amount: 0,
    })
    .await
    .unwrap_err();
    assert!(matches!(err, FaucetError::Config(_)));

    let err = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        agent: "not-an-address",
        paymaster: &config.paymaster_address,
        amount: 1_000,
    })
    .await
    .unwrap_err();
    assert!(matches!(err, FaucetError::Core(_)));
    assert!(ledger.as_mock().unwrap().submitted().is_empty());

    let bad_paymaster = String::from("bad address");
    let err = fund_paymaster(PaymasterFundingOptions {
        config: &config,
        wallet: &wallet,
        ledger: &ledger,
        agent: &agent,
        paymaster: &bad_paymaster,
        amount: 1_000,
    })
    .await
    .unwrap_err();
    assert!(matches!(err, FaucetError::Config(_)));
    assert!(ledger.as_mock().unwrap().submitted().is_empty());
}

#[test]
fn default_config_keys_are_wired() {
    let config = FaucetConfig {
        keystore_path: PathBuf::from("k.json"),
        ..Default::default()
    };
    assert_eq!(config.paymaster_address, "sc1paymaster");
    assert_eq!(config.paymaster_deposit_amount, 1_000);
    assert!(config.validate().is_ok());
}
