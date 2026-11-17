//! Per-source throttle of `POST /login`: a GCRA limiter keyed by the client address (the `governor` crate), plus the
//! trusted-proxy aware resolution of that address. The STS LDAP login limiter of the S3 server has the same shape
//! (token bucket per source IP, `X-Real-IP` / `X-Forwarded-For` honoured only behind an allow-listed proxy).
//!
//! Every login attempt takes one cell: a source gets [`LOGIN_BURST`] attempts at once and then one more every
//! [`LOGIN_REFILL`]; a throttled attempt is answered `429` with `Retry-After` before the credentials are looked at, so
//! parallel guessing cannot outrun the bucket. The clock is a type parameter so the tests drive time by hand.
use governor::clock::{Clock, DefaultClock};
use governor::middleware::NoOpMiddleware;
use governor::state::keyed::DashMapStateStore;
use governor::{Quota, RateLimiter};
use hyper::header::HeaderMap;
use std::net::IpAddr;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// LOGIN_BURST is how many login attempts one source may make in a row.
pub const LOGIN_BURST: u32 = 20;
/// LOGIN_REFILL is the time it takes to earn one more attempt (10 per minute sustained).
pub const LOGIN_REFILL: Duration = Duration::from_secs(6);
/// SWEEP_EVERY is the number of admissions between two sweeps of the idle sources.
const SWEEP_EVERY: u64 = 256;
/// UNKNOWN_SOURCE is the key of a request whose peer address is not known.
const UNKNOWN_SOURCE: &str = "unknown";

/// LoginGate decides whether a login attempt of a source may proceed.
pub trait LoginGate: Send + Sync {
    /// admit takes one cell of the source; `Err(secs)` is the time to wait before the next attempt.
    fn admit(&self, source: &str) -> Result<(), u64>;
}

/// SourceLimiter is the per-source limiter over the clock `C`.
pub struct SourceLimiter<C: Clock> {
    clock: C,
    limiter: RateLimiter<String, DashMapStateStore<String>, C, NoOpMiddleware<C::Instant>>,
    admissions: AtomicU64,
}

impl SourceLimiter<DefaultClock> {
    /// standard is the production limiter: [`LOGIN_BURST`] attempts, [`LOGIN_REFILL`] per extra attempt, real time.
    pub fn standard() -> SourceLimiter<DefaultClock> {
        SourceLimiter::with_clock(LOGIN_BURST, LOGIN_REFILL, DefaultClock::default())
    }
}

impl<C: Clock + Clone> SourceLimiter<C> {
    /// with_clock builds a limiter of `burst` attempts that earns one per `refill` on `clock`.
    pub fn with_clock(burst: u32, refill: Duration, clock: C) -> SourceLimiter<C> {
        let burst = NonZeroU32::new(burst).unwrap_or(NonZeroU32::MIN);
        let quota = Quota::with_period(refill).unwrap_or_else(|| Quota::per_second(NonZeroU32::MIN)).allow_burst(burst);
        let limiter = RateLimiter::dashmap_with_clock(quota, clock.clone());
        SourceLimiter { clock, limiter, admissions: AtomicU64::new(0) }
    }

    fn sweep_due(&self) -> bool {
        self.admissions.fetch_add(1, Ordering::Relaxed) % SWEEP_EVERY == SWEEP_EVERY - 1
    }
}

fn ceil_secs(d: Duration) -> u64 {
    (d.as_secs() + u64::from(d.subsec_nanos() > 0)).max(1)
}

impl<C> LoginGate for SourceLimiter<C>
where
    C: Clock + Clone + Send + Sync,
    C::Instant: Send + Sync,
{
    fn admit(&self, source: &str) -> Result<(), u64> {
        if self.sweep_due() {
            self.limiter.retain_recent();
        }
        match self.limiter.check_key(&source.to_string()) {
            Ok(_) => Ok(()),
            Err(not_until) => Err(ceil_secs(not_until.wait_time_from(self.clock.now()))),
        }
    }
}

/// canonical_ip parses a bare or bracketed address and maps IPv4-mapped IPv6 addresses to IPv4.
fn canonical_ip(raw: &str) -> Option<String> {
    let t = raw.trim().trim_start_matches('[').trim_end_matches(']');
    t.parse::<IpAddr>().ok().map(|ip| ip.to_canonical().to_string())
}

fn header_values(headers: &HeaderMap, name: &str) -> String {
    let all: Vec<&str> = headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect();
    all.join(",")
}

/// forwarded_ip is the client address a trusted proxy reports: a clean `X-Real-IP`, else the first address of the
/// `X-Forwarded-For` chain, walked right to left, that is not a trusted proxy itself (a client cannot forge that).
fn forwarded_ip(headers: &HeaderMap, trusted: &dyn Fn(&str) -> bool) -> Option<String> {
    if let Some(real) = canonical_ip(&header_values(headers, "x-real-ip")) {
        return Some(real);
    }
    let chain = header_values(headers, "x-forwarded-for");
    chain.rsplit(',').filter_map(canonical_ip).find(|ip| !trusted(ip))
}

/// source_ip is the throttling key of a request: the peer address, or, when the peer is an allow-listed proxy, the
/// client address it forwards.
pub fn source_ip(peer: Option<IpAddr>, headers: &HeaderMap, trusted: &dyn Fn(&str) -> bool) -> String {
    let Some(peer) = peer else { return UNKNOWN_SOURCE.to_string() };
    let peer = peer.to_canonical().to_string();
    if trusted(&peer) {
        if let Some(client) = forwarded_ip(headers, trusted) {
            return client;
        }
    }
    peer
}

#[cfg(test)]
mod tests {
    use super::*;
    use governor::clock::FakeRelativeClock;

    fn limiter() -> (SourceLimiter<FakeRelativeClock>, FakeRelativeClock) {
        let clock = FakeRelativeClock::default();
        (SourceLimiter::with_clock(3, Duration::from_secs(6), clock.clone()), clock)
    }

    #[test]
    fn a_burst_is_admitted_then_throttled_with_a_retry_hint() {
        let (l, _clock) = limiter();
        for _ in 0..3 {
            assert!(l.admit("10.0.0.1").is_ok());
        }
        assert_eq!(l.admit("10.0.0.1"), Err(6));
    }

    #[test]
    fn sources_do_not_share_a_bucket() {
        let (l, _clock) = limiter();
        for _ in 0..3 {
            l.admit("10.0.0.1").unwrap();
        }
        assert!(l.admit("10.0.0.1").is_err());
        assert!(l.admit("10.0.0.2").is_ok());
    }

    #[test]
    fn one_attempt_is_earned_per_refill_period() {
        let (l, clock) = limiter();
        for _ in 0..3 {
            l.admit("a").unwrap();
        }
        clock.advance(Duration::from_secs(5));
        assert_eq!(l.admit("a"), Err(1));
        clock.advance(Duration::from_secs(1));
        assert!(l.admit("a").is_ok());
        assert!(l.admit("a").is_err());
    }

    #[test]
    fn an_idle_source_gets_the_full_burst_back() {
        let (l, clock) = limiter();
        for _ in 0..3 {
            l.admit("a").unwrap();
        }
        clock.advance(Duration::from_secs(60));
        for _ in 0..3 {
            assert!(l.admit("a").is_ok());
        }
        assert!(l.admit("a").is_err());
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.append(*k, v.parse().unwrap());
        }
        h
    }

    fn proxy_is_trusted(ip: &str) -> bool {
        ip == "192.168.0.10" || ip == "192.168.0.11"
    }

    #[test]
    fn forwarded_headers_of_an_untrusted_peer_are_ignored() {
        let h = headers(&[("x-forwarded-for", "1.2.3.4"), ("x-real-ip", "5.6.7.8")]);
        let peer = Some("203.0.113.9".parse().unwrap());
        assert_eq!(source_ip(peer, &h, &proxy_is_trusted), "203.0.113.9");
    }

    #[test]
    fn a_trusted_proxy_reports_the_client_in_x_real_ip() {
        let h = headers(&[("x-real-ip", "198.51.100.7")]);
        let peer = Some("192.168.0.10".parse().unwrap());
        assert_eq!(source_ip(peer, &h, &proxy_is_trusted), "198.51.100.7");
    }

    #[test]
    fn the_forwarded_chain_is_walked_from_the_right_skipping_trusted_hops() {
        let h = headers(&[("x-forwarded-for", "9.9.9.9, 198.51.100.7, 192.168.0.11")]);
        let peer = Some("192.168.0.10".parse().unwrap());
        assert_eq!(source_ip(peer, &h, &proxy_is_trusted), "198.51.100.7");
    }

    #[test]
    fn a_trusted_proxy_without_usable_headers_falls_back_to_the_peer() {
        let h = headers(&[("x-forwarded-for", "not-an-ip, 192.168.0.11")]);
        let peer = Some("192.168.0.10".parse().unwrap());
        assert_eq!(source_ip(peer, &h, &proxy_is_trusted), "192.168.0.10");
        assert_eq!(source_ip(None, &h, &proxy_is_trusted), "unknown");
    }

    #[test]
    fn mapped_ipv4_peers_share_the_ipv4_key() {
        let peer = Some("::ffff:203.0.113.9".parse().unwrap());
        assert_eq!(source_ip(peer, &HeaderMap::new(), &proxy_is_trusted), "203.0.113.9");
    }
}
