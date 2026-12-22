//! Node-side `PaymasterBackend` adapter (S5-core-P06, ADR-0032).
//!
//! The API crate owns the `agent_sponsorTx` method layer; this adapter
//! supplies the node facts: the on-chain deposit read via
//! [`BlockchainFacade::paymaster_deposit`], deterministic height-window
//! quota consumption via [`PaymasterQuota`], and the operator policy from
//! [`PaymasterConfig`]. Every decision is a pure function of chain state,
//! config and injected height — no wall clock, no RNG, no fabricated data.
//!
//! Wiring is deliberately left to the caller: construct with
//! [`NodePaymaster::new`] and hand the result to the API context.

#![cfg(feature = "rpc")]

use crate::blockchain::BlockchainFacade;
use crate::config::PaymasterConfig;
use crate::storage::PaymasterQuota;
use std::sync::Arc;
use strangecoin_api::paymaster::PaymasterBackend;

/// Production `PaymasterBackend` over the node facade and quota store.
pub struct NodePaymaster {
    facade: Arc<BlockchainFacade>,
    quota: Arc<PaymasterQuota>,
    config: PaymasterConfig,
    allowed_methods: Vec<[u8; 4]>,
}

impl NodePaymaster {
    /// Build the adapter. Invalid `allowed_methods` hex entries are skipped
    /// once here; an empty result denies every method (fail-closed).
    pub fn new(
        facade: Arc<BlockchainFacade>,
        quota: Arc<PaymasterQuota>,
        config: PaymasterConfig,
    ) -> Self {
        let allowed_methods = config
            .allowed_methods
            .iter()
            .filter_map(|selector| parse_selector(selector))
            .collect();
        Self {
            facade,
            quota,
            config,
            allowed_methods,
        }
    }
}

/// Parse a 4-byte selector (`0xa9059cbb` or bare `a9059cbb`). Invalid
/// entries return `None` and are dropped by the constructor.
fn parse_selector(raw: &str) -> Option<[u8; 4]> {
    let digits = raw.strip_prefix("0x").unwrap_or(raw);
    if digits.len() != 8 {
        return None;
    }
    let bytes = hex::decode(digits).ok()?;
    let array: [u8; 4] = bytes.try_into().ok()?;
    Some(array)
}

impl PaymasterBackend for NodePaymaster {
    fn contract(&self) -> &str {
        &self.config.contract
    }

    fn deposit(&self, agent: &str) -> u64 {
        self.facade.paymaster_deposit(&self.config.contract, agent)
    }

    fn floor(&self) -> u64 {
        self.config.deposit_floor
    }

    fn window_blocks(&self) -> u64 {
        self.config.quota_window_blocks
    }

    fn per_agent_quota(&self) -> u64 {
        self.config.per_agent_quota
    }

    fn consume_quota(&self, agent: &str, height: u64) -> Result<u64, String> {
        self.quota.try_consume(
            agent,
            height,
            self.config.quota_window_blocks,
            self.config.per_agent_quota,
        )
    }

    fn whitelist(&self) -> &[String] {
        &self.config.whitelist
    }

    fn allowed_methods(&self) -> &[[u8; 4]] {
        &self.allowed_methods
    }

    fn max_gas_per_op(&self) -> u64 {
        self.config.max_gas_per_op
    }

    fn rate_limit_per_minute(&self) -> u64 {
        self.config.rate_limit_per_minute
    }

    fn quota_used(&self, agent: &str, height: u64) -> Option<u64> {
        self.quota
            .used(agent, height, self.config.quota_window_blocks)
            .ok()
    }
}
