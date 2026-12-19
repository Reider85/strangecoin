//! Paymaster seam for the live `agent_sponsorTx` family (ADR-0032).
//!
//! The API crate stays monolith-free: policy and quota are provided by a
//! node-side implementation of [`PaymasterBackend`], injected into
//! [`crate::context::ApiContext`]. Every method is pure or height-keyed —
//! no wall clock, no RNG, no fabricated sponsorship.

/// Deterministic per-agent sponsor policy and on-chain deposit view.
pub trait PaymasterBackend: Send + Sync {
    /// Configured paymaster contract address (on-chain deposit holder).
    fn contract(&self) -> &str;

    /// On-chain deposit of `agent` at the configured contract.
    fn deposit(&self, agent: &str) -> u64;

    /// Consensus-visible deposit floor (ADR-0032 §4).
    fn floor(&self) -> u64;

    /// Height-window length and per-agent quota (ADR-0032 §4).
    fn window_blocks(&self) -> u64;
    fn per_agent_quota(&self) -> u64;

    /// Atomic per-agent quota consumption for the current height window.
    /// Returns the counter value after consumption; `Err` means exhausted.
    fn consume_quota(&self, agent: &str, height: u64) -> Result<u64, String>;

    /// Whitelisted agent identities (empty = deny all, fail-closed).
    fn whitelist(&self) -> &[String];

    /// Allowed method selectors (empty = deny all, fail-closed).
    fn allowed_methods(&self) -> &[[u8; 4]];

    /// Maximum declared gas per sponsored operation.
    fn max_gas_per_op(&self) -> u64;

    /// Per-minute rate limit for sponsored operations (V-48 mitigation #2).
    fn rate_limit_per_minute(&self) -> u64;
}
