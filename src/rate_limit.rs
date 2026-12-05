//! Per-client request limiting for the read-only API.
//!
//! A read-only reconciler still costs something: an API token leaked to a
//! dashboard refresh loop can turn every poll into an RPC read once its cache
//! window expires, and the same token is the only thing between an internet
//! client and the upstream chain RPC. This module is the token bucket that
//! keeps one caller from spending the whole minute's budget, exactly the shape
//! the deployment docs promised but never implemented.
//!
//! Two properties matter more than throughput:
//!
//! - **The bucket is per client, and the client is the peer address.** The API
//!   has a single bearer token, so the token cannot identify anyone; the
//!   transport peer can. When no peer address is available (an in-process
//!   caller such as a test or a future unix socket) every such request shares
//!   one bucket rather than bypassing the limiter.
//! - **Memory is bounded.** Buckets live in a map keyed by address, so the map
//!   needs an eviction rule or a scan of the IPv6 space becomes a memory leak.
//!   Idle buckets are dropped first, then the least recently seen client.
//!
//! The clock is passed in instead of read, so the refill and eviction rules are
//! tested without sleeping.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How many client buckets one process keeps before evicting.
///
/// Sized for the accidental case (a shared NAT, a script that ignores
/// `Retry-After`), not for a hostile address sweep: an attacker who rotates
/// source addresses still costs one map slot per address, and this ceiling is
/// what keeps that cost flat.
pub const DEFAULT_MAX_CLIENTS: usize = 4096;

/// How long an untouched bucket survives before the next sweep reclaims it.
pub const DEFAULT_IDLE_TIMEOUT_SECONDS: u64 = 600;

/// Who a bucket belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientKey {
    /// The transport peer address, when the server can see one.
    Peer(IpAddr),
    /// A caller with no transport peer (in-process router calls). They share
    /// one bucket: "unknown" is not a reason to skip the limit.
    Unidentified,
}

/// The outcome of one request against a bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The request may proceed. `remaining` is whole tokens left, `reset_seconds`
    /// is the time until the bucket is full again (rounded up).
    Allowed { remaining: u64, reset_seconds: u64 },
    /// The bucket was empty. `retry_after_seconds` is when one token returns.
    Rejected {
        retry_after_seconds: u64,
        reset_seconds: u64,
    },
}

#[derive(Debug)]
struct Bucket {
    tokens: f64,
    refilled_at: Instant,
    seen_at: Instant,
}

#[derive(Debug)]
struct Buckets {
    by_client: HashMap<ClientKey, Bucket>,
}

/// A per-client token bucket.
///
/// The bucket is sized in requests per minute: capacity is the whole minute's
/// allowance, so a caller may burst that many requests and then refills at
/// `per_minute / 60` per second. `None` (from [`RateLimiter::new`]) means
/// limiting is off, which is the default.
#[derive(Debug)]
pub struct RateLimiter {
    per_minute: u32,
    capacity: f64,
    refill_per_second: f64,
    max_clients: usize,
    idle_timeout: Duration,
    buckets: Mutex<Buckets>,
}

impl RateLimiter {
    /// Builds a limiter for `per_minute` requests. `None` disables limiting;
    /// zero is treated as disabled rather than "reject everything", because a
    /// zero limit is almost always a placeholder in a config template.
    pub fn new(per_minute: u32) -> Option<Self> {
        Self::with_limits(
            per_minute,
            DEFAULT_MAX_CLIENTS,
            Duration::from_secs(DEFAULT_IDLE_TIMEOUT_SECONDS),
        )
    }

    /// Same as [`RateLimiter::new`] with explicit bounds, for tests.
    pub fn with_limits(
        per_minute: u32,
        max_clients: usize,
        idle_timeout: Duration,
    ) -> Option<Self> {
        if per_minute == 0 || max_clients == 0 {
            return None;
        }
        let capacity = f64::from(per_minute);
        Some(Self {
            per_minute,
            capacity,
            refill_per_second: capacity / 60.0,
            max_clients,
            idle_timeout,
            buckets: Mutex::new(Buckets {
                by_client: HashMap::new(),
            }),
        })
    }

    /// The configured ceiling, for the `RateLimit-Limit` header.
    pub fn limit(&self) -> u64 {
        u64::from(self.per_minute)
    }

    /// Charges one request to `key`.
    pub fn acquire(&self, key: ClientKey, now: Instant) -> Decision {
        let mut buckets = self
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if buckets.by_client.len() >= self.max_clients {
            self.evict_locked(&mut buckets, now);
        }
        let capacity = self.capacity;
        let refill = self.refill_per_second;
        let bucket = buckets.by_client.entry(key).or_insert(Bucket {
            tokens: capacity,
            refilled_at: now,
            seen_at: now,
        });
        let elapsed = now.saturating_duration_since(bucket.refilled_at);
        if !elapsed.is_zero() {
            bucket.tokens = (bucket.tokens + elapsed.as_secs_f64() * refill).min(capacity);
            bucket.refilled_at = now;
        }
        bucket.seen_at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Decision::Allowed {
                remaining: bucket.tokens.floor() as u64,
                reset_seconds: seconds_until(capacity - bucket.tokens, refill),
            }
        } else {
            Decision::Rejected {
                retry_after_seconds: seconds_until(1.0 - bucket.tokens, refill),
                reset_seconds: seconds_until(capacity - bucket.tokens, refill),
            }
        }
    }

    /// Drops idle buckets, then the least recently seen ones, until there is
    /// room for one more client. Runs while the map lock is held.
    fn evict_locked(&self, buckets: &mut Buckets, now: Instant) {
        buckets
            .by_client
            .retain(|_, bucket| now.saturating_duration_since(bucket.seen_at) < self.idle_timeout);
        while buckets.by_client.len() >= self.max_clients {
            let oldest = buckets
                .by_client
                .iter()
                .min_by_key(|(_, bucket)| bucket.seen_at)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else { break };
            buckets.by_client.remove(&oldest);
        }
    }
}

/// Whole seconds (rounded up, at least one) until `tokens_needed` refill.
fn seconds_until(tokens_needed: f64, refill_per_second: f64) -> u64 {
    if refill_per_second <= 0.0 {
        return 0;
    }
    let seconds = (tokens_needed.max(0.0) / refill_per_second).ceil();
    if seconds <= 0.0 {
        0
    } else {
        seconds as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEER: ClientKey = ClientKey::Peer(IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 7)));
    const OTHER: ClientKey = ClientKey::Peer(IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 8)));

    fn limiter(per_minute: u32) -> RateLimiter {
        RateLimiter::with_limits(per_minute, 8, Duration::from_secs(600))
            .unwrap_or_else(|| panic!("limiter must build for {per_minute}/min"))
    }

    #[test]
    fn zero_disables_the_limiter_instead_of_rejecting_everything() {
        assert!(RateLimiter::new(0).is_none());
        assert!(RateLimiter::new(1).is_some());
    }

    #[test]
    fn a_minute_of_requests_fits_and_the_next_one_is_rejected() {
        let limiter = limiter(3);
        let now = Instant::now();
        for expected in [2, 1, 0] {
            match limiter.acquire(PEER, now) {
                Decision::Allowed { remaining, .. } => assert_eq!(remaining, expected),
                other => panic!("request within the budget was rejected: {other:?}"),
            }
        }
        match limiter.acquire(PEER, now) {
            Decision::Rejected {
                retry_after_seconds,
                reset_seconds,
            } => {
                // One token every 20 seconds at 3/min; the first one is a full
                // token away, not a rounding-error retry.
                assert_eq!(retry_after_seconds, 20);
                assert_eq!(reset_seconds, 60);
            }
            other => panic!("request over the budget was allowed: {other:?}"),
        }
    }

    #[test]
    fn tokens_refill_with_time_and_stop_at_the_capacity() {
        let limiter = limiter(2);
        let start = Instant::now();
        for _ in 0..2 {
            assert!(matches!(
                limiter.acquire(PEER, start),
                Decision::Allowed { .. }
            ));
        }
        // 30 seconds at 2/min refills exactly one token.
        let later = start + Duration::from_secs(30);
        match limiter.acquire(PEER, later) {
            Decision::Allowed { remaining, .. } => assert_eq!(remaining, 0),
            other => panic!("a refilled token was rejected: {other:?}"),
        }
        // An hour later the bucket is full again, not four times over.
        let much_later = start + Duration::from_secs(3_600);
        match limiter.acquire(PEER, much_later) {
            Decision::Allowed {
                remaining,
                reset_seconds,
            } => {
                assert_eq!(remaining, 1, "capacity must cap the refill");
                assert_eq!(reset_seconds, 30, "one token at 2/min is 30s away");
            }
            other => panic!("a long-idle bucket was rejected: {other:?}"),
        }
    }

    #[test]
    fn each_client_spends_its_own_bucket() {
        let limiter = limiter(1);
        let now = Instant::now();
        assert!(matches!(
            limiter.acquire(PEER, now),
            Decision::Allowed { .. }
        ));
        assert!(matches!(
            limiter.acquire(OTHER, now),
            Decision::Allowed { .. }
        ));
        assert!(matches!(
            limiter.acquire(PEER, now),
            Decision::Rejected { .. }
        ));
    }

    #[test]
    fn requests_without_a_peer_share_one_bucket_instead_of_bypassing_it() {
        let limiter = limiter(1);
        let now = Instant::now();
        assert!(matches!(
            limiter.acquire(ClientKey::Unidentified, now),
            Decision::Allowed { .. }
        ));
        assert!(matches!(
            limiter.acquire(ClientKey::Unidentified, now),
            Decision::Rejected { .. }
        ));
    }

    #[test]
    fn idle_buckets_are_reclaimed_before_memory_grows() {
        let limiter = RateLimiter::with_limits(1, 2, Duration::from_secs(60))
            .unwrap_or_else(|| panic!("limiter must build"));
        let start = Instant::now();
        let third = ClientKey::Peer(IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 9)));
        limiter.acquire(PEER, start);
        limiter.acquire(OTHER, start);
        // Both existing buckets are idle by the time the third client arrives.
        let later = start + Duration::from_secs(61);
        assert!(matches!(
            limiter.acquire(third, later),
            Decision::Allowed { .. }
        ));
        let buckets = limiter
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            buckets.by_client.len(),
            1,
            "stale buckets must not outlive their idle timeout"
        );
    }

    #[test]
    fn a_busy_map_evicts_the_least_recently_seen_client() {
        let limiter = RateLimiter::with_limits(1, 2, Duration::from_secs(600))
            .unwrap_or_else(|| panic!("limiter must build"));
        let start = Instant::now();
        let third = ClientKey::Peer(IpAddr::V4(std::net::Ipv4Addr::new(203, 0, 113, 9)));
        limiter.acquire(PEER, start);
        // OTHER is seen last, so PEER is the eviction victim.
        limiter.acquire(OTHER, start + Duration::from_secs(1));
        limiter.acquire(third, start + Duration::from_secs(2));
        let buckets = limiter
            .buckets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(buckets.by_client.len(), 2);
        assert!(!buckets.by_client.contains_key(&PEER));
        assert!(buckets.by_client.contains_key(&OTHER));
        assert!(buckets.by_client.contains_key(&third));
    }
}
