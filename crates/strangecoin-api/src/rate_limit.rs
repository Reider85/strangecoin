//! Deterministic token-bucket rate limiting for the JSON-RPC surface
//! (S4-core-P01).
//!
//! The algorithm mirrors the Stage 2 `PeerRateLimiter` token bucket (ADR-0023)
//! but is intentionally re-implemented here: `strangecoin-api` must not pull
//! the whole `strangecoin-net` stack (Noise/DNSSEC/gossip) into the RPC layer.
//! This is a recorded FBP in `docs/spec/rpc_api.md`.
//!
//! Time is injected via `try_consume_at` so every verdict is a pure function
//! of `(bucket state, key, now_ms)`. Wall clock is read only in the production
//! wrapper `try_consume` — the same `tick_at` edge pattern as Stage 2/3.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Fixed-point scale: one token = `SCALE` stored units. With `SCALE = 1000`
/// and `refill_per_sec` tokens/second, the refill per millisecond is exactly
/// `refill_per_sec` stored units — no floating point anywhere in the path.
const SCALE: u64 = 1000;

/// Token-bucket parameters (all deterministic, no wall clock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenBucketConfig {
    /// Maximum burst (tokens).
    pub capacity: u32,
    /// Sustained refill (tokens per second).
    pub refill_per_sec: u32,
    /// Upper bound on tracked keys; a new key is rejected when full.
    pub max_keys: usize,
}

impl Default for TokenBucketConfig {
    fn default() -> Self {
        TokenBucketConfig {
            capacity: 100,
            refill_per_sec: 20,
            max_keys: 10_000,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: u64,
    last_ms: u64,
}

/// Per-key token buckets. All state is in-memory and bounded.
#[derive(Debug, Clone)]
pub struct TokenBucketRateLimiter {
    config: TokenBucketConfig,
    buckets: HashMap<String, Bucket>,
}

impl TokenBucketRateLimiter {
    /// Create a limiter with the given parameters.
    pub fn new(config: TokenBucketConfig) -> Self {
        TokenBucketRateLimiter {
            config,
            buckets: HashMap::new(),
        }
    }

    /// Deterministic verdict for `key` at injected time `now_ms`.
    /// Returns `true` when one token was consumed, `false` when the request
    /// must be rejected. Equal inputs (including bucket history) always
    /// produce equal verdicts.
    pub fn try_consume_at(&mut self, key: &str, now_ms: u64) -> bool {
        let cap = u64::from(self.config.capacity).saturating_mul(SCALE);
        let Some(bucket) = self.buckets.get_mut(key) else {
            if self.buckets.len() >= self.config.max_keys {
                return false;
            }
            self.buckets.insert(
                key.to_string(),
                Bucket {
                    tokens: cap.saturating_sub(SCALE),
                    last_ms: now_ms,
                },
            );
            return true;
        };

        let elapsed_ms = now_ms.saturating_sub(bucket.last_ms);
        let refill = elapsed_ms.saturating_mul(u64::from(self.config.refill_per_sec));
        bucket.tokens = cap.min(bucket.tokens.saturating_add(refill));
        bucket.last_ms = now_ms;
        if bucket.tokens < SCALE {
            return false;
        }
        bucket.tokens -= SCALE;
        true
    }

    /// Production edge: read the wall clock once, then delegate to the pure
    /// `try_consume_at` path.
    pub fn try_consume(&mut self, key: &str) -> bool {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.try_consume_at(key, now_ms)
    }

    /// Number of currently tracked keys (for bounded-memory tests).
    pub fn tracked_keys(&self) -> usize {
        self.buckets.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_refill_is_deterministic() {
        let config = TokenBucketConfig {
            capacity: 2,
            refill_per_sec: 1,
            max_keys: 8,
        };
        let mut a = TokenBucketRateLimiter::new(config);
        let mut b = TokenBucketRateLimiter::new(config);
        for (t, expected) in [
            (0u64, true),
            (0, true),
            (0, false),
            (999, false),
            (1000, true),
            (1000, false),
        ] {
            assert_eq!(a.try_consume_at("peer", t), expected);
            assert_eq!(b.try_consume_at("peer", t), expected);
        }
        assert_eq!(a.tracked_keys(), 1);
    }

    #[test]
    fn unknown_keys_are_bounded() {
        let config = TokenBucketConfig {
            capacity: 1,
            refill_per_sec: 1,
            max_keys: 1,
        };
        let mut limiter = TokenBucketRateLimiter::new(config);
        assert!(limiter.try_consume_at("a", 0));
        assert!(!limiter.try_consume_at("b", 0));
        assert_eq!(limiter.tracked_keys(), 1);
    }

    #[test]
    fn non_monotonic_clock_does_not_refill() {
        let mut limiter = TokenBucketRateLimiter::new(TokenBucketConfig {
            capacity: 1,
            refill_per_sec: 1,
            max_keys: 4,
        });
        assert!(limiter.try_consume_at("a", 1000));
        assert!(!limiter.try_consume_at("a", 1000));
        assert!(!limiter.try_consume_at("a", 999));
    }
}
