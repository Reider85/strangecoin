pub use strangecoin_core::consensus::*;

/// S5-core-P02: integer tail-emission parameters replace the previous unused
/// `tail_emission_rate: f64` field (no floats on the consensus path). Defaults
/// keep older genesis files readable; the activation height is `null` until a
/// public-network SCIP allocates it.
#[derive(serde::Deserialize)]
pub struct GenesisConfig {
    pub format_version: u8,
    pub network_id: u32,
    pub chain_id: u32,
    pub timestamp: u64,
    pub initial_holder_pubkey: String,
    pub initial_amount: u64,
    pub block_reward: u64,
    #[serde(default = "default_tail_rate_num")]
    pub tail_rate_num: u64,
    #[serde(default = "default_tail_rate_den")]
    pub tail_rate_den: u64,
    #[serde(default)]
    pub tail_emission_activation_height: Option<u64>,
    /// S5-core-P03: initial EIP-1559 base fee in atomic units per gas.
    #[serde(default = "default_initial_base_fee_per_gas")]
    pub base_fee_per_gas_initial: u64,
    /// S5-core-P03: hard floor for the base fee (never adjusted below).
    #[serde(default = "default_base_fee_floor")]
    pub base_fee_floor: u64,
    /// S5-core-P07: min stake in atomic units and the 5%-of-supply ceiling.
    /// These are informational/genesis-validation fields: core pure functions
    /// use the same pinned constants, so an override cannot silently diverge.
    #[serde(default = "default_min_stake_atomic")]
    pub min_stake_atomic: u64,
    #[serde(default = "default_max_stake_fraction_num")]
    pub max_stake_fraction_num: u64,
    #[serde(default = "default_max_stake_fraction_den")]
    pub max_stake_fraction_den: u64,
    pub max_supply_pre_tail: u64,
    pub target_block_time: u64,
    pub retarget_interval: u64,
    pub genesis_hash: String,
}

fn default_tail_rate_num() -> u64 {
    strangecoin_core::economics::emission::TAIL_RATE_NUMERATOR
}

fn default_tail_rate_den() -> u64 {
    strangecoin_core::economics::emission::TAIL_RATE_DENOMINATOR
}

fn default_initial_base_fee_per_gas() -> u64 {
    strangecoin_core::economics::fee_market::DEFAULT_INITIAL_BASE_FEE_PER_GAS
}

fn default_base_fee_floor() -> u64 {
    strangecoin_core::economics::fee_market::DEFAULT_BASE_FEE_FLOOR
}

fn default_min_stake_atomic() -> u64 {
    strangecoin_core::economics::staking::MIN_STAKE_ATOMIC
}

fn default_max_stake_fraction_num() -> u64 {
    strangecoin_core::economics::staking::MAX_STAKE_FRACTION_NUM
}

fn default_max_stake_fraction_den() -> u64 {
    strangecoin_core::economics::staking::MAX_STAKE_FRACTION_DEN
}

// BUG-S0-015 / SCIP-0001: no genesis private key in code.
// The testnet seed-derived key is burned; mainnet must use an offline-generated
// key (pubkey only in genesis.json). See docs/SCIP/scip-0001-genesis-key-replacement.md.

pub fn load_genesis(path: &str) -> Result<crate::Block, crate::error::StrangecoinError> {
    let json = std::fs::read_to_string(path)?;
    let genesis: GenesisConfig = serde_json::from_str(&json)?;

    // Enforce network_id == chain_id (invariant #10)
    if genesis.network_id != genesis.chain_id {
        return Err(crate::error::StrangecoinError::GenesisNetworkMismatch {
            network_id: genesis.network_id,
            chain_id: genesis.chain_id,
        });
    }
    // S5-core-P02: a zero denominator would make the activation forecast
    // undefined — fail closed on the genesis file, never divide by zero.
    if genesis.tail_rate_den == 0 {
        return Err(crate::error::StrangecoinError::ConfigError(
            "genesis tail_rate_den must not be zero".into(),
        ));
    }
    // S5-core-P03: a floor above the initial base fee would make the first
    // adjustment snap upward; reject the genesis rather than fabricate a fee.
    if genesis.base_fee_floor > genesis.base_fee_per_gas_initial {
        return Err(crate::error::StrangecoinError::ConfigError(
            "genesis base_fee_floor must not exceed base_fee_per_gas_initial".into(),
        ));
    }
    // S5-core-P07: fail closed on degenerate staking constants instead of
    // silently disagreeing with the pure-core rules.
    if genesis.min_stake_atomic == 0
        || genesis.max_stake_fraction_den == 0
        || genesis.max_stake_fraction_num > genesis.max_stake_fraction_den
        || genesis.min_stake_atomic != strangecoin_core::economics::staking::MIN_STAKE_ATOMIC
        || genesis.max_stake_fraction_num
            != strangecoin_core::economics::staking::MAX_STAKE_FRACTION_NUM
        || genesis.max_stake_fraction_den
            != strangecoin_core::economics::staking::MAX_STAKE_FRACTION_DEN
    {
        return Err(crate::error::StrangecoinError::ConfigError(
            "genesis staking constants must match the pinned core constants (1000 SC / 5%)".into(),
        ));
    }

    let pk_hex = genesis
        .initial_holder_pubkey
        .strip_prefix("0x")
        .unwrap_or(&genesis.initial_holder_pubkey);
    let pk_bytes = hex::decode(pk_hex)?;
    let public_key = secp256k1::PublicKey::from_slice(&pk_bytes)?;
    let initial_holder_addr = crate::address::encode_address(&public_key, genesis.network_id)?;

    let genesis_tx = crate::Transaction::coinbase(
        "genesis",
        &initial_holder_addr,
        genesis.initial_amount,
        genesis.chain_id,
    );

    let target_bytes =
        hex::decode("ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff")?;
    let mut target_arr = [0u8; 32];
    target_arr.copy_from_slice(&target_bytes);

    let mut block = crate::Block {
        scip_signals: 0,
        base_fee_per_gas: genesis.base_fee_per_gas_initial,
        index: 0,
        timestamp: genesis.timestamp,
        transactions: vec![genesis_tx],
        previous_hash: "0".repeat(64),
        hash: String::new(),
        nonce: 0,
        target: hex::encode(target_arr),
        consensus_version: strangecoin_core::consensus::CURRENT_CONSENSUS_VERSION,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);

    let hash = strangecoin_core::serialize::block_hash(&block);
    block.hash = hex::encode(hash);
    Ok(block)
}

pub fn validate_genesis(
    block: &crate::Block,
    chain_id: u32,
) -> Result<(), crate::error::StrangecoinError> {
    if strangecoin_core::consensus::is_regtest(chain_id) {
        return Ok(());
    }
    let expected = match chain_id {
        strangecoin_core::consensus::CHAIN_ID_MAINNET => {
            strangecoin_core::consensus::EXPECTED_GENESIS_HASH
        }
        strangecoin_core::consensus::CHAIN_ID_TESTNET => {
            strangecoin_core::consensus::EXPECTED_TESTNET_GENESIS_HASH
        }
        other => {
            return Err(crate::error::StrangecoinError::ConfigError(format!(
                "unknown network ID: {}",
                other
            )));
        }
    };
    let hash = strangecoin_core::serialize::block_hash(block);
    if hash != expected {
        return Err(crate::error::StrangecoinError::GenesisMismatch {
            expected,
            got: hash,
        });
    }
    Ok(())
}

/// Genesis file name for a public network (regtest builds its own genesis).
pub fn genesis_file_for_chain(chain_id: u32) -> Option<std::path::PathBuf> {
    let file_name = match chain_id {
        strangecoin_core::consensus::CHAIN_ID_MAINNET => "genesis.json",
        strangecoin_core::consensus::CHAIN_ID_TESTNET => "genesis-testnet.json",
        _ => return None,
    };
    let exe_path =
        std::env::current_exe().expect("Не удалось определить путь к исполняемому файлу");
    let exe_dir = exe_path
        .parent()
        .expect("Не удалось получить директорию исполняемого файла");
    Some(exe_dir.join(file_name))
}

/// The deterministic regtest genesis (BUG-S1-004): built in code, no file,
/// no expected-hash pin — regtest chains are disposable.
pub fn regtest_genesis_block(consensus_version: u32) -> crate::Block {
    use strangecoin_core::consensus::CHAIN_ID_REGTEST;

    let genesis_tx = crate::Transaction::coinbase(
        "genesis",
        "regtest_initial_holder",
        1_000_000_000,
        CHAIN_ID_REGTEST,
    );
    let target_bytes =
        hex::decode("ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff")
            .expect("valid target hex");
    let mut target_arr = [0u8; 32];
    target_arr.copy_from_slice(&target_bytes);
    let mut block = crate::Block {
        scip_signals: 0,
        base_fee_per_gas: strangecoin_core::economics::fee_market::REGTEST_INITIAL_BASE_FEE_PER_GAS,
        index: 0,
        timestamp: 0,
        transactions: vec![genesis_tx],
        previous_hash: "0".repeat(64),
        hash: String::new(),
        nonce: 0,
        target: hex::encode(target_arr),
        consensus_version,
        state_root: [0u8; 32],
        tx_root: [0u8; 32],
        receipts_root: [0u8; 32],
    };
    block.tx_root = strangecoin_core::serialize::compute_tx_root(&block.transactions);
    block.hash = hex::encode(strangecoin_core::serialize::block_hash(&block));
    block
}
