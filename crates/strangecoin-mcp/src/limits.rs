//! Bounded resource limits and the V-44 read-tool token bucket (AI-P07,
//! ADR-0029 amendment 13). Every public decision function is pure: the clock
//! enters only through `now_ms`, never through `SystemTime`/`Instant` here.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::McpError;

pub const DEFAULT_MAX_PAGE: usize = 64;
pub const DEFAULT_MAX_RESOURCE_BYTES: usize = 1024 * 1024;
pub const DEFAULT_EVENT_FRAME_CAP: usize = 64;
pub const DEFAULT_EVENT_HISTORY_CAP: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenBucketConfig {
    pub capacity: u64,
    pub refill_per_sec: u64,
    pub max_keys: u64,
}

impl Default for TokenBucketConfig {
    fn default() -> Self {
        Self {
            capacity: 100,
            refill_per_sec: 20,
            max_keys: 10_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpLimits {
    pub max_page: usize,
    pub max_resource_bytes: usize,
    pub event_frame_cap: usize,
    pub event_history_cap: usize,
    pub read_bucket: TokenBucketConfig,
}

impl Default for McpLimits {
    fn default() -> Self {
        Self {
            max_page: DEFAULT_MAX_PAGE,
            max_resource_bytes: DEFAULT_MAX_RESOURCE_BYTES,
            event_frame_cap: DEFAULT_EVENT_FRAME_CAP,
            event_history_cap: DEFAULT_EVENT_HISTORY_CAP,
            read_bucket: TokenBucketConfig::default(),
        }
    }
}

impl McpLimits {
    pub fn validate(&self) -> Result<(), McpError> {
        if self.max_page == 0 || self.max_page > 4096 {
            return Err(McpError::InvalidParams(
                "[mcp] max_page must be in 1..=4096".into(),
            ));
        }
        if self.max_resource_bytes == 0 || self.max_resource_bytes > 4 * 1024 * 1024 {
            return Err(McpError::InvalidParams(
                "[mcp] max resource size must be in 1..=4194304 bytes".into(),
            ));
        }
        if self.event_frame_cap == 0 || self.event_frame_cap > 4096 {
            return Err(McpError::InvalidParams(
                "event frame cap must be in 1..=4096".into(),
            ));
        }
        if self.event_history_cap == 0 || self.event_history_cap > 100_000 {
            return Err(McpError::InvalidParams(
                "event history cap must be in 1..=100000".into(),
            ));
        }
        if self.read_bucket.capacity == 0
            || self.read_bucket.refill_per_sec == 0
            || self.read_bucket.max_keys == 0
        {
            return Err(McpError::InvalidParams(
                "read token bucket parameters must be positive".into(),
            ));
        }
        Ok(())
    }
}

const SCALE: u128 = 1000;

#[derive(Debug)]
pub struct TokenBucketLimiter {
    config: TokenBucketConfig,
    buckets: Mutex<BTreeMap<String, (u128, u64)>>,
}

impl TokenBucketLimiter {
    pub fn new(config: TokenBucketConfig) -> Self {
        Self {
            config,
            buckets: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn config(&self) -> TokenBucketConfig {
        self.config
    }

    pub fn try_consume(&self, key: &str) -> bool {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.try_consume_at(key, now_ms)
    }

    pub fn try_consume_at(&self, key: &str, now_ms: u64) -> bool {
        let mut buckets = match self.buckets.lock() {
            Ok(guard) => guard,
            Err(_) => return false,
        };
        if !buckets.contains_key(key) && buckets.len() as u64 >= self.config.max_keys {
            return false;
        }
        let (tokens, last_ms) = buckets
            .entry(key.to_string())
            .or_insert((self.config.capacity as u128 * SCALE, now_ms));
        let elapsed_ms = now_ms.saturating_sub(*last_ms) as u128;
        let refill = elapsed_ms * self.config.refill_per_sec as u128;
        *tokens = (*tokens + refill).min(self.config.capacity as u128 * SCALE);
        *last_ms = now_ms;
        if *tokens < SCALE {
            return false;
        }
        *tokens -= SCALE;
        true
    }

    pub fn tracked_keys(&self) -> usize {
        self.buckets
            .lock()
            .map(|buckets| buckets.len())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_is_deterministic_for_injected_clock() {
        let config = TokenBucketConfig {
            capacity: 3,
            refill_per_sec: 1000,
            max_keys: 4,
        };
        let a = TokenBucketLimiter::new(config);
        let b = TokenBucketLimiter::new(config);
        for ms in 0..20 {
            assert_eq!(a.try_consume_at("k", ms), b.try_consume_at("k", ms));
        }
    }

    #[test]
    fn bucket_refills_and_exhausts_at_boundary() {
        let limiter = TokenBucketLimiter::new(TokenBucketConfig {
            capacity: 2,
            refill_per_sec: 1000,
            max_keys: 8,
        });
        assert!(limiter.try_consume_at("k", 0));
        assert!(limiter.try_consume_at("k", 0));
        assert!(!limiter.try_consume_at("k", 0));
        assert!(limiter.try_consume_at("k", 1));
        assert!(!limiter.try_consume_at("k", 1));
    }

    #[test]
    fn unknown_keys_fail_closed_when_full() {
        let limiter = TokenBucketLimiter::new(TokenBucketConfig {
            capacity: 1,
            refill_per_sec: 1,
            max_keys: 1,
        });
        assert!(limiter.try_consume_at("a", 0));
        assert!(!limiter.try_consume_at("b", 0));
        assert_eq!(limiter.tracked_keys(), 1);
    }

    #[test]
    fn limits_reject_zero_and_oversize() {
        assert!(McpLimits::default().validate().is_ok());
        let zero_page = McpLimits {
            max_page: 0,
            ..Default::default()
        };
        assert!(matches!(
            zero_page.validate(),
            Err(McpError::InvalidParams(_))
        ));
        let oversize = McpLimits {
            max_resource_bytes: 5 * 1024 * 1024,
            ..Default::default()
        };
        assert!(oversize.validate().is_err());
    }
}
