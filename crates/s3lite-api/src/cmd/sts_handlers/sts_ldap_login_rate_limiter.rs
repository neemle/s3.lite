use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::sts_handlers::StsLDAPLoginReservation;
use crate::cmd::sts_handlers::StsLDAPLoginKeyLimiterSet;

// stsLDAPLoginRateLimiter throttles LDAP STS logins per source IP. It does not
// bucket by username on purpose: a username-keyed bucket is shared across all
// sources, so a single client sending bad-password attempts for a known account
// could keep that account's bucket drained and lock the legitimate user out.
//
// Scope of protection: the per-source bucket caps the attempt rate from any one
// source, and the uniform auth-failure response (not this limiter) is what hides
// whether a username exists. It does not stop attackers who spread across many
// sources (botnets, IPv6 address rotation) or the residual bind-timing side
// channel; those are accepted limitations of an in-memory, per-source control.
pub struct StsLDAPLoginRateLimiter {
    pub(crate) source: Arc<StsLDAPLoginKeyLimiterSet>,
}

impl StsLDAPLoginRateLimiter {
pub fn reserve(&self, source_ip: &str) -> Option<StsLDAPLoginReservation> {
        // An empty source IP means we could not identify the peer; do not throttle
        // rather than collapse every such request into one shared bucket.
        if source_ip == "" {
            return Some(StsLDAPLoginReservation { source: None });
        }

        let source = StsLDAPLoginKeyLimiterSet::reserve(&self.source, utc_now(), source_ip);
        let source = source?;
        Some(StsLDAPLoginReservation { source: Some(source) })
    }
}
