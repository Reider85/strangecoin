//! S4-core-P06: persistent per-IP / per-address daily faucet limiter.
//!
//! The UTC-day reset is pure arithmetic on an injected timestamp: the same
//! `(ip, address, now_secs)` always produces the same verdict. Wall-clock
//! access exists only in [`FaucetLimiter::try_consume`], the ops-service edge;
//! no consensus or VM path ever reads it (prompt-stage4.md §S4-core-P06).

use std::sync::{Arc, Mutex};

use strangecoin_storage::{Cf, RocksDbEngine, StorageEngine, StorageError, WriteBatchOp};

use super::error::FaucetError;

pub const SECONDS_PER_DAY: u64 = 86_400;

pub fn utc_day(now_secs: u64) -> u64 {
    now_secs / SECONDS_PER_DAY
}

pub fn retry_after_sec(now_secs: u64) -> u64 {
    SECONDS_PER_DAY - (now_secs % SECONDS_PER_DAY)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitVerdict {
    Allowed {
        day: u64,
    },
    RateLimited {
        scope: &'static str,
        retry_after_sec: u64,
    },
}

fn read_count<E: StorageEngine>(engine: &E, key: &[u8]) -> Result<u64, FaucetError> {
    match engine.get(Cf::Meta, key)? {
        None => Ok(0),
        Some(bytes) if bytes.len() == 8 => {
            let array: [u8; 8] = bytes.try_into().expect("length checked");
            Ok(u64::from_be_bytes(array))
        }
        Some(_) => Err(FaucetError::Storage(StorageError::Corrupt(
            "faucet rate-limit counter is not an 8-byte BE u64",
        ))),
    }
}

pub struct FaucetLimiter<E: StorageEngine> {
    engine: E,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    per_ip: u64,
    per_address: u64,
    // The trait has no compare-and-swap: guard check+put so concurrent HTTP
    // handlers cannot both spend the same daily slot. RocksDB is exclusive
    // per process, so this lock covers all in-process callers.
    lock: Mutex<()>,
}

impl FaucetLimiter<RocksDbEngine> {
    pub fn open(
        path: impl AsRef<std::path::Path>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        per_ip: u64,
        per_address: u64,
    ) -> Result<Self, FaucetError> {
        Ok(Self::new(
            RocksDbEngine::open(path)?,
            clock,
            per_ip,
            per_address,
        ))
    }
}

impl<E: StorageEngine> FaucetLimiter<E> {
    pub fn new(
        engine: E,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        per_ip: u64,
        per_address: u64,
    ) -> Self {
        Self {
            engine,
            clock,
            per_ip,
            per_address,
            lock: Mutex::new(()),
        }
    }

    /// Injected/ops clock value (no wall-clock read inside pure paths).
    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    /// Production edge: the ONLY place in the faucet that reads wall clock.
    pub fn try_consume(&self, ip: &str, address: &str) -> Result<LimitVerdict, FaucetError> {
        let now = (self.clock)();
        self.try_consume_at(ip, address, now)
    }

    pub fn try_consume_at(
        &self,
        ip: &str,
        address: &str,
        now_secs: u64,
    ) -> Result<LimitVerdict, FaucetError> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let day = utc_day(now_secs);
        let ip_key = format!("faucet/ip/{day}/{ip}").into_bytes();
        let address_key = format!("faucet/addr/{day}/{address}").into_bytes();
        let ip_count = read_count(&self.engine, &ip_key)?;
        let address_count = read_count(&self.engine, &address_key)?;
        let retry = retry_after_sec(now_secs);
        if ip_count >= self.per_ip {
            return Ok(LimitVerdict::RateLimited {
                scope: "ip",
                retry_after_sec: retry,
            });
        }
        if address_count >= self.per_address {
            return Ok(LimitVerdict::RateLimited {
                scope: "address",
                retry_after_sec: retry,
            });
        }
        self.engine.write_batch(vec![
            WriteBatchOp::Put {
                cf: Cf::Meta,
                key: ip_key,
                value: (ip_count + 1).to_be_bytes().to_vec(),
            },
            WriteBatchOp::Put {
                cf: Cf::Meta,
                key: address_key,
                value: (address_count + 1).to_be_bytes().to_vec(),
            },
        ])?;
        Ok(LimitVerdict::Allowed { day })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestDir;

    fn limiter(
        dir: &TestDir,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> FaucetLimiter<RocksDbEngine> {
        FaucetLimiter::open(dir.path().join("db"), clock, 1, 1).expect("open limiter db")
    }

    #[test]
    fn utc_day_and_retry_are_deterministic() {
        assert_eq!(utc_day(0), 0);
        assert_eq!(utc_day(SECONDS_PER_DAY - 1), 0);
        assert_eq!(utc_day(SECONDS_PER_DAY), 1);
        assert_eq!(retry_after_sec(0), SECONDS_PER_DAY);
        assert_eq!(retry_after_sec(SECONDS_PER_DAY - 1), 1);
    }

    #[test]
    fn second_request_per_ip_is_rejected_and_persists_across_reopen() {
        let dir = TestDir::new("faucet_limit_ip");
        let clock: Arc<dyn Fn() -> u64 + Send + Sync> = Arc::new(|| 1_000);
        {
            let limiter = limiter(&dir, clock.clone());
            assert_eq!(
                limiter.try_consume("192.0.2.1", "rsc1one").unwrap(),
                LimitVerdict::Allowed { day: 0 }
            );
            assert_eq!(
                limiter.try_consume("192.0.2.1", "rsc1two").unwrap(),
                LimitVerdict::RateLimited {
                    scope: "ip",
                    retry_after_sec: SECONDS_PER_DAY - 1_000,
                }
            );
        }
        {
            let limiter = limiter(&dir, clock.clone());
            assert!(matches!(
                limiter.try_consume("192.0.2.1", "rsc1three").unwrap(),
                LimitVerdict::RateLimited { scope: "ip", .. }
            ));
        }
        assert_eq!(utc_day(1_000), 0);
    }

    #[test]
    fn per_address_limit_is_independent_of_ip() {
        let dir = TestDir::new("faucet_limit_addr");
        let clock: Arc<dyn Fn() -> u64 + Send + Sync> = Arc::new(|| 42);
        let limiter = limiter(&dir, clock);
        assert!(matches!(
            limiter.try_consume("192.0.2.10", "rsc1addr").unwrap(),
            LimitVerdict::Allowed { .. }
        ));
        assert!(matches!(
            limiter.try_consume("192.0.2.11", "rsc1addr").unwrap(),
            LimitVerdict::RateLimited {
                scope: "address",
                ..
            }
        ));
        assert!(matches!(
            limiter.try_consume("192.0.2.12", "rsc1other").unwrap(),
            LimitVerdict::Allowed { .. }
        ));
    }

    #[test]
    fn utc_day_rollover_resets_the_quota() {
        let dir = TestDir::new("faucet_limit_day");
        let seconds = Arc::new(std::sync::atomic::AtomicU64::new(SECONDS_PER_DAY - 1));
        let clock_seconds = seconds.clone();
        let clock: Arc<dyn Fn() -> u64 + Send + Sync> =
            Arc::new(move || clock_seconds.load(std::sync::atomic::Ordering::SeqCst));
        let limiter = limiter(&dir, clock);
        assert!(matches!(
            limiter.try_consume("192.0.2.1", "rsc1addr").unwrap(),
            LimitVerdict::Allowed { day: 0 }
        ));
        seconds.store(SECONDS_PER_DAY, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            limiter.try_consume("192.0.2.1", "rsc1addr").unwrap(),
            LimitVerdict::Allowed { day: 1 }
        );
    }
}
